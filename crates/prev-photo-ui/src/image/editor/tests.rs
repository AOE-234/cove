use super::*;
use prev_image::ImageFormat;
use prev_image::edit::Strength;
use prev_image::encode::{self, DEFAULT_JPEG_QUALITY, SaveFormat};
use std::path::Path;
use std::time::Duration;

#[test]
fn walkthrough_saved_photo_tracks_the_written_branch_across_late_saves() {
    let mut editor = Editor::new(Frame {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
        delay: Duration::ZERO,
    });
    let strength = |strength| {
        Some(Sharpen {
            strength,
            ..Sharpen::default()
        })
    };
    editor.change(|stack| stack.sharpen(strength(Strength::Standard)));
    let saving = editor.stack.operations().to_vec();
    editor.change(EditStack::undo);
    assert!(editor.is_saved());
    editor.saved(1, Some(saving));
    assert!(!editor.is_saved(), "the earlier write just reached disk");
    editor.change(EditStack::redo);
    assert!(editor.is_saved());
    editor.change(|stack| stack.sharpen(strength(Strength::Strong)));
    assert!(!editor.is_saved());
    editor.change(EditStack::undo);
    assert!(editor.is_saved());
    editor.change(EditStack::undo);
    editor.change(|stack| {
        stack.push(Operation::Rotate(1));
        true
    });
    assert!(!editor.is_saved(), "same depth but a different branch");
}

#[test]
fn incomplete_previews_are_refused() {
    for width in [2, PREVIEW_SIDE + 1] {
        let editor = Editor::new(Frame {
            width,
            height: 1,
            pixels: vec![0; 4],
            delay: Duration::ZERO,
        });
        assert!(editor.render_preview()().is_none());
    }
}

#[test]
fn parallel_burn_in_keeps_every_mark_across_band_edges() {
    let count = 1001 * 1003;
    let mut frame = Frame {
        width: 1001,
        height: 1003,
        pixels: [200, 100, 0, 255].repeat(count),
        delay: Duration::ZERO,
    };
    let marks = [0, 0, 255, 128].repeat(count);
    frame = burn_in(frame, &marks);
    assert!(
        frame
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [100, 50, 128, 255])
    );
}

#[test]
fn markup_pages_suit_the_image() {
    assert_eq!(markup_scale(400, 300), 1.0);
    assert_eq!(markup_scale(4000, 3000), 5.0);
    let frame = Frame {
        width: 1600,
        height: 1200,
        pixels: vec![255; 1600 * 1200 * 4],
        delay: Duration::ZERO,
    };
    let path = markup_document((frame.width, frame.height), &frame.pixels).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let name = path.to_path_buf();
    drop(path);
    assert!(!name.exists());
    assert!(bytes.starts_with(b"%PDF"));
}

#[test]
fn burn_in_matches_original_blend_for_every_pair_of_alpha_values() {
    let mut frame = Frame {
        width: 256,
        height: 256,
        pixels: Vec::new(),
        delay: Duration::ZERO,
    };
    let mut layer = Vec::new();
    let mut expected = Vec::new();
    for base in 0..=255u8 {
        for ink in 0..=255u8 {
            let mut pixel = [255, ink, 7, base];
            let mark = [base, 0, 231, ink];
            frame.pixels.extend(pixel);
            layer.extend(mark);
            if ink != 0 {
                let top = f32::from(ink) / 255.;
                let bottom = f32::from(base) / 255. * (1. - top);
                let alpha = top + bottom;
                for c in 0..3 {
                    pixel[c] = ((f32::from(mark[c]) * top + f32::from(pixel[c]) * bottom) / alpha)
                        .round() as u8;
                }
                pixel[3] = (alpha * 255.).round() as u8;
            }
            expected.extend(pixel);
        }
    }
    assert!(burn_in(frame, &layer).pixels == expected);
}

#[test]
fn markup_at_two_x_matches_the_compressed_photo_before_during_and_after_a_mark() {
    use prev_pdf::annotation::{Annotation, Kind, Rgb, new_id};
    use prev_pdf::engine::{Bitmap, Engine};
    use prev_pdf::geometry::{PixelRect, Rect, Size};
    use prev_pdf::mupdf_engine::MupdfEngine;

    for transparent in [false, true] {
        let mut frame = Frame {
            width: 1600,
            height: 1200,
            pixels: vec![0; 1600 * 1200 * 4],
            delay: Duration::ZERO,
        };
        for (i, pixel) in frame.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *pixel = [
                i as u8,
                (i / 1600) as u8,
                73,
                if transparent { (i / 13) as u8 } else { 255 },
            ];
        }
        let page = markup_document((frame.width, frame.height), &frame.pixels).unwrap();
        let mut now = prev_pdf::mupdf_engine::PhotoEngine::default()
            .open(&page)
            .unwrap();
        let old = prev_pdf::image_document(
            &Bitmap {
                width: frame.width,
                height: frame.height,
                pixels: frame.pixels,
            },
            Size::new(800., 600.),
        )
        .unwrap();
        let mut reference = MupdfEngine.open_bytes(&old).unwrap();
        let mut mark = Annotation::new(new_id(), Kind::Square, Rect::new(205., 152., 560., 405.));
        mark.style.fill = Some(Rgb::CREAM_CORAL);
        for state in 0..3 {
            for doc in [&mut now, &mut reference] {
                match state {
                    1 => doc.add_annotation(0, &mark, None).unwrap(),
                    2 => {
                        doc.remove_annotation(0, &mark.id).unwrap();
                    }
                    _ => {}
                }
            }
            let actual = now.display(0).unwrap();
            let expected = reference.display(0).unwrap();
            let tiles = [
                (2., 0, 1600, 1200),
                (2., 512, 512, 512),
                (1.375, 0, 512, 512),
            ];
            for (scale, x, width, height) in tiles {
                let area = PixelRect {
                    x,
                    y: 0,
                    width,
                    height,
                };
                assert_eq!(
                    actual.render(scale, area).unwrap(),
                    expected.render(scale, area).unwrap()
                );
            }
        }
    }
}

#[test]
fn export_choices() {
    assert_eq!(
        format_for_choice("jpeg", "best"),
        Some(SaveFormat::Jpeg { quality: 98 })
    );
    assert_eq!(
        format_for_choice("jpeg", "nonsense"),
        Some(SaveFormat::Jpeg {
            quality: DEFAULT_JPEG_QUALITY
        })
    );
    assert_eq!(
        EXPORT_FORMATS
            .iter()
            .map(|(id, ..)| *id)
            .collect::<Vec<_>>(),
        ["png", "jpeg", "webp", "tiff", "bmp"]
    );
    assert_eq!(format_for_choice("heic", "high"), None);
    assert_eq!(default_format_choice(ImageFormat::Raw, false), "jpeg");
    assert_eq!(default_format_choice(ImageFormat::Png, false), "png");
    assert_eq!(default_format_choice(ImageFormat::Gif, true), "jpeg");
    assert_eq!(export_name(Path::new("/p/IMG_1.CR2"), "jpeg"), "IMG_1.jpg");
    assert_eq!(
        export_name(Path::new("/p/drawing.svg"), "png"),
        "drawing.png"
    );
    for (id, ..) in EXPORT_FORMATS {
        assert!(
            format_for_choice(id, DEFAULT_QUALITY_CHOICE).is_some(),
            "{id}"
        );
    }
}

#[test]
fn extension_checks() {
    let jpeg = SaveFormat::Jpeg { quality: 90 };
    assert!(extension_matches(Path::new("/a/photo.JPEG"), jpeg));
    assert!(extension_matches(Path::new("/a/photo.jpg"), jpeg));
    assert!(!extension_matches(Path::new("/a/photo.png"), jpeg));
    assert!(!extension_matches(Path::new("/a/photo"), SaveFormat::Png));
    assert!(extension_matches(
        Path::new("/a/scan.tif"),
        SaveFormat::Tiff
    ));
    assert_eq!(format_label("webp"), "WebP (lossless)");
}

#[test]
fn proportional_sizes() {
    assert_eq!(proportional((4000, 3000), Some(800), None), (800, 600));
    assert_eq!(proportional((4000, 3000), None, Some(300)), (400, 300));
    assert_eq!(proportional((10, 10), None, None), (10, 10));
}

#[test]
fn selections_become_crops() {
    assert_eq!(
        selection_to_crop((50.0, 80.0, 10.0, 20.0), (100, 100)),
        Some(CropRect {
            x: 10,
            y: 20,
            width: 40,
            height: 60
        })
    );
    assert_eq!(
        selection_to_crop((-10.0, -10.0, 500.0, 50.0), (100, 100)),
        Some(CropRect {
            x: 0,
            y: 0,
            width: 100,
            height: 50
        })
    );
    assert_eq!(selection_to_crop((5.0, 5.0, 5.2, 50.0), (100, 100)), None);
    // Edges between two pixels never reach past the picture.
    assert_eq!(
        selection_to_crop((0.5, 0.0, 100.0, 99.5), (100, 100)),
        Some(CropRect {
            x: 1,
            y: 0,
            width: 99,
            height: 100
        })
    );
}

#[test]
fn opening_snapshot_shares_pixels_when_the_photo_already_fits() {
    let editor = Editor::new(Frame {
        width: 2,
        height: 1,
        pixels: vec![100, 80, 70, 255, 20, 10, 5, 255],
        delay: Duration::ZERO,
    });
    assert_eq!(Some(editor.render_full()()), editor.render_preview()());
    assert_eq!(editor.protected_bytes(), 8);
}

#[test]
fn previews_scale_crops_to_the_small_copy() {
    let pixels = [10u8, 20, 30, 255].repeat(3200 * 1600);
    let mut editor = Editor::new(Frame {
        width: 3200,
        height: 1600,
        pixels,
        delay: Duration::ZERO,
    });
    assert!(editor.change(|stack| {
        stack.push(Operation::Crop(CropRect {
            x: 0,
            y: 0,
            width: 1600,
            height: 800,
        }));
        true
    }));
    assert_eq!(editor.output_size(), (1600, 800));
    let preview = editor.render_preview()().unwrap();
    assert_eq!(
        (preview.width, preview.height),
        (800, 400),
        "half of the 1600 wide preview"
    );
    assert!(!editor.is_saved());
}

#[test]
fn saving_in_place_writes_the_edited_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pic.png");
    let frame = Frame {
        width: 2,
        height: 2,
        pixels: vec![255; 16],
        delay: Duration::ZERO,
    };
    std::fs::write(&path, encode::encode(&frame, SaveFormat::Png).unwrap()).unwrap();
    let dark = Frame {
        pixels: [0, 0, 0, 255].repeat(4),
        ..frame
    };
    save_in_place(&path, &dark, SaveFormat::Png, false).unwrap();
    let decoded = prev_image::decode::decode_file(&path, ImageFormat::Png).unwrap();
    assert_eq!(&decoded.frames[0].pixels[..4], &[0, 0, 0, 255]);
}
