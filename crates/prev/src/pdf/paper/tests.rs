use super::*;
use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;

fn sample() -> Arc<dyn PageDisplay> {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
        /Resources << /XObject << /P 5 0 R >> /Font << /F 6 0 R >> >> >>"
            .to_vec(),
        stream_object(
            "",
            b"q 60 0 0 40 30 20 cm /P Do Q \
            0.05 g 100 50 70 35 re f 1 g 110 60 5 5 re f \
            0.2 0.7 0.5 rg 120 10 20 20 re f \
            0 g BT /F 18 Tf 5 80 Td (Paper) Tj ET",
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 4 /Height 1 \
            /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[0, 120, 178, 255],
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]);
    MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap()
}

fn pixel(image: &Bitmap, x: usize, y: usize) -> &[u8] {
    let i = 4 * (y * image.width as usize + x);
    &image.pixels[i..i + 4]
}

fn drawing(content: &[u8]) -> Arc<dyn PageDisplay> {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 460 460] /Contents 4 0 R \
            /Resources << /Font << /F 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]);
    MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap()
}

#[test]
fn gray_bars_stand_out_on_dark_paper_without_changing_a_caption_or_color_key() {
    // The three bars of the reported chart have the same fill as the new paper.
    // Include horizontal bars and a grid line which crosses the data.
    let source = drawing(
        b"0 g 65 405 200 14 re f 0.35 g 65 370 120 14 re f \
          0.8 g 40 220 380 1 re f \
          0.13 g 65 181 54 80 re f 165 181 54 120 re f 265 181 54 160 re f \
          0.09 0.42 0.9 rg 365 181 54 160 re f \
          0 g 40 180 400 1 re f BT /F 14 Tf 67 160 Td (A) Tj 100 0 Td (B) Tj ET \
          0 g 40 54 365 50 re f 1 g BT /F 16 Tf 60 74 Td (Which is lowest?) Tj ET",
    );
    for scale in [0.5, 2.] {
        let at = |n: usize| (n as f32 * scale) as usize;
        let area = PixelRect {
            x: 0,
            y: 0,
            width: at(460) as u32,
            height: at(460) as u32,
        };
        let original = source.render(scale, area).unwrap();
        for mode in [PaperMode::Night, PaperMode::Hearth] {
            let display = for_screen(source.clone(), mode);
            let dark = display.render(scale, area).unwrap();
            let luminance = |rgba: &[u8]| Rgb::from_rgb8(rgba[0], rgba[1], rgba[2]).luminance();
            for (x, y) in [(90, 205), (190, 165), (290, 125), (90, 48), (90, 83)] {
                let bar = pixel(&dark, at(x), at(y));
                let paper = pixel(&dark, at(x), at(y - 12));
                assert_eq!(paper, mode.page());
                let contrast = (luminance(bar) + 0.05) / (luminance(paper) + 0.05);
                assert!(contrast >= 3., "{mode:?} bar at {x}, {y}: {contrast}:1");
            }
            assert_eq!(
                pixel(&dark, at(390), at(200)),
                pixel(&original, at(390), at(200))
            );
            for y in at(356)..at(406) {
                let start = 4 * (y * dark.width as usize + at(40));
                let range = start..start + 4 * at(365);
                assert_eq!(&dark.pixels[range.clone()], &original.pixels[range]);
            }
            let tile = display
                .render(
                    scale,
                    PixelRect {
                        x: at(80) as i32,
                        y: at(202) as i32,
                        width: 12,
                        height: 12,
                    },
                )
                .unwrap();
            for y in 0..12 {
                for x in 0..12 {
                    assert_eq!(pixel(&tile, x, y), pixel(&dark, at(80) + x, at(202) + y));
                }
            }
        }
        assert_eq!(
            original,
            for_screen(source.clone(), PaperMode::Original)
                .render(scale, area)
                .unwrap()
        );
    }
}

#[test]
fn a_dark_page_stays_dark_even_on_tiles_without_text() {
    let source = drawing(b"0.13 g 0 0 460 460 re f 1 g BT /F 18 Tf 60 74 Td (Answers) Tj ET");
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 460,
        height: 460,
    };
    let original = source.render(1., area).unwrap();
    for mode in [PaperMode::Night, PaperMode::Hearth] {
        assert_eq!(
            original,
            for_screen(source.clone(), mode).render(1., area).unwrap()
        );
    }
}

#[test]
fn pictures_dark_panels_and_chart_colors_keep_their_original_values_at_any_scale() {
    let source = sample();
    let paper = Paper::new(source.clone(), &NIGHT);
    for scale in [1., 1.6, 3.] {
        let (width, height) = prev_pdf::engine::page_pixels(source.size(), scale);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let original = source.render(scale, area).unwrap();
        let changed = paper.render(scale, area).unwrap();
        assert_eq!(pixel(&changed, 1, 1), NIGHT[255]);
        for (x, y) in [
            (32, 44),
            (54, 65),
            (71, 62),
            (86, 69),
            (107, 25),
            (112, 37),
            (130, 80),
        ] {
            let (x, y) = ((x as f32 * scale) as usize, (y as f32 * scale) as usize);
            assert_eq!(pixel(&changed, x, y), pixel(&original, x, y));
        }
        assert_eq!(original, source.render(scale, area).unwrap());
        let tile = paper
            .render(
                scale,
                PixelRect {
                    x: 31,
                    y: 38,
                    width: 59,
                    height: 42,
                },
            )
            .unwrap();
        for y in 0..42 {
            for x in 0..59 {
                assert_eq!(pixel(&tile, x, y), pixel(&changed, 31 + x, 38 + y));
            }
        }
    }
    assert_eq!(
        paper.search("paper").unwrap(),
        source.search("paper").unwrap()
    );
}

#[test]
fn off_returns_the_source_and_changed_ink_keeps_transparency() {
    let source = sample();
    assert!(Arc::ptr_eq(
        &source,
        &for_screen(source.clone(), PaperMode::Original)
    ));
    assert_eq!(pen(Rgb::BLACK, PaperMode::Original), Rgb::BLACK);
    assert_eq!(pen(Rgb::BLACK, PaperMode::Night).channels(), NIGHT[0][..3]);
    assert!(pen(Rgb::from_rgb8(0, 0, 128), PaperMode::Night).luminance() > 0.13);
    for rgb in [[57, 120, 221], [21, 165, 133], [218, 86, 84]] {
        assert_eq!(
            pen(Rgb::from_channels(rgb), PaperMode::Night).channels(),
            rgb
        );
    }
    let mut alpha = vec![[0, 0, 0, 0], [255, 255, 255, 50], [80, 154, 153, 200]];
    let original = alpha.clone();
    paint(alpha.as_flattened_mut(), &NIGHT);
    assert_eq!(alpha, original);
}

#[test]
fn overlapping_highlights_and_images_agree_on_both_sides_of_a_tile_seam() {
    use prev_pdf::geometry::Rect;
    let areas = [
        OriginalColorArea {
            rect: Rect::new(0., 0., 74., 5.),
            highlight: true,
        },
        OriginalColorArea {
            rect: Rect::new(35., 0., 98., 5.),
            highlight: true,
        },
        OriginalColorArea {
            rect: Rect::new(22.25, 0., 65.25, 5.),
            highlight: false,
        },
    ];
    let render = |x, width| {
        let mut image = Bitmap {
            width,
            height: 6,
            pixels: vec![255; width as usize * 24],
        };
        let area = PixelRect {
            x,
            y: 0,
            width,
            height: 6,
        };
        recolor(&mut image, area, 1., &areas, &NIGHT);
        image
    };
    let full = render(0, 110);
    for x in 0..110 {
        let expected = if (22..66).contains(&x) {
            [255; 4]
        } else {
            NIGHT[255]
        };
        assert_eq!(pixel(&full, x, 1), expected);
        assert_eq!(pixel(&full, x, 5), NIGHT[255]);
    }
    for start in [0, 22, 33, 49, 75] {
        let tile = render(start, 33);
        for x in 0..33 {
            assert_eq!(pixel(&tile, x, 1), pixel(&full, start as usize + x, 1));
        }
    }
}

#[test]
fn full_page_grayscale_photographs_and_clean_scans_are_distinct() {
    fn raster(values: &[u8]) -> Arc<dyn PageDisplay> {
        let bytes = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 384 384] /Contents 4 0 R \
            /Resources << /XObject << /P 5 0 R >> >> >>"
                .to_vec(),
            stream_object("", b"q 384 0 0 384 0 0 cm /P Do Q"),
            stream_object(
                "/Type /XObject /Subtype /Image /Width 384 /Height 384 \
                /ColorSpace /DeviceGray /BitsPerComponent 8",
                values,
            ),
        ]);
        MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap()
    }
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 384,
        height: 384,
    };
    let mut values = vec![255; 384 * 384];
    for row in values
        .as_chunks_mut::<384>()
        .0
        .iter_mut()
        .skip(24)
        .step_by(20)
    {
        for x in (34..350).step_by(5) {
            row[x..x + 2].fill(16);
        }
    }
    let scan = raster(&values);
    let dark = for_screen(scan, PaperMode::Night).render(1., area).unwrap();
    assert_eq!(pixel(&dark, 1, 1), NIGHT[255]);
    assert_eq!(pixel(&dark, 34, 24), NIGHT[16]);
    // Even a small continuous tone illustration on that scan retains its
    // original polarity. A full grayscale ramp is also a picture.
    for start in [320, 0] {
        for row in values.as_chunks_mut::<384>().0.iter_mut().skip(start) {
            for (i, p) in row.iter_mut().enumerate() {
                *p = (255 * i / 383) as u8;
            }
        }
        let photo = raster(&values);
        let dark = for_screen(photo.clone(), PaperMode::Night)
            .render(1., area)
            .unwrap();
        assert_eq!(dark, photo.render(1., area).unwrap());
    }
}

#[test]
fn a_clipped_color_scale_and_an_invisible_fill_do_not_preserve_all_the_paper() {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
            /Resources << /Shading << /S 5 0 R >> /ExtGState << /Hidden << /ca 0 >> >> >> >>"
            .to_vec(),
        stream_object(
            "",
            b"q 10 10 80 35 re W n /S sh Q \
            q /Hidden gs 0 g 0 0 200 100 re f Q",
        ),
        b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [10 10 90 10] \
            /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> \
            /Extend [true true] >>"
            .to_vec(),
    ]);
    let source = MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap();
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    };
    let original = source.render(1., area).unwrap();
    for mode in [PaperMode::Night, PaperMode::Hearth] {
        let dark = for_screen(source.clone(), mode).render(1., area).unwrap();
        for x in 10..90 {
            assert_eq!(pixel(&dark, x, 60), pixel(&original, x, 60));
        }
        assert_eq!(pixel(&dark, 12, 10), mode.page());
        assert_eq!(pixel(&dark, 120, 60), mode.page());
    }
}

#[test]
fn navy_bars_remain_distinct_on_each_paper() {
    let source = drawing(
        b"0.00 0.12549 0.37647 rg 67 112 50 150 re f \
          0.0902 0.21176 0.36471 rg 161 112 50 90 re f \
          0.12941 0.34902 0.40392 rg 255 112 50 120 re f \
          0.08627 0.41961 0.89804 rg 349 112 50 150 re f",
    );
    let area = PixelRect { x: 0, y: 0, width: 460, height: 460 };
    let original = source.render(1., area).unwrap();
    let light = |p: &[u8]| Rgb::from_rgb8(p[0], p[1], p[2]).luminance();
    for mode in [PaperMode::Night, PaperMode::Hearth] {
        let image = for_screen(source.clone(), mode).render(1., area).unwrap();
        let background = pixel(&image, 50, 300);
        assert_eq!(background, mode.page());
        let mut previous = None;
        for x in [92, 186, 280, 374] {
            let bar = pixel(&image, x, 300);
            let contrast = (light(bar) + 0.05) / (light(background) + 0.05);
            assert!(contrast >= 3., "{mode:?} at {x}: {contrast}");
            assert!(bar[2] > bar[1] && bar[1] > bar[0]);
            assert_ne!(previous, Some(bar));
            previous = Some(bar);
        }
        assert_eq!(pixel(&image, 374, 300), pixel(&original, 374, 300));
    }
}

#[test]
fn dark_bars_use_perceived_brightness_even_with_a_bright_channel() {
    // The first three bars and the blue key are from the second review chart.
    // Also cover saturated red, violet, a muted blue and a navy caption.
    let source = drawing(
        b"0 0 0.50197 rg 30 80 36 150 re f \
          0.18432 0.32942 0.59216 rg 84 80 36 90 re f \
          0 0 0.5451 rg 138 80 36 120 re f \
          0.08628 0.41961 0.89804 rg 192 80 36 150 re f \
          0.7 0 0 rg 246 80 36 100 re f \
          0.48 0.1 0.7 rg 300 80 36 125 re f \
          0.41177 0.41177 0.66275 rg 354 80 36 135 re f \
          0 0 0.50197 rg 30 290 360 60 re f \
          1 g BT /F 18 Tf 60 318 Td (Results) Tj ET",
    );
    let light = |p: &[u8]| Rgb::from_rgb8(p[0], p[1], p[2]).luminance();
    for scale in [0.5, 2.] {
        let px = |x: usize| (x as f32 * scale) as usize;
        let area = PixelRect {
            x: 0,
            y: 0,
            width: px(460) as u32,
            height: px(460) as u32,
        };
        let original = source.render(scale, area).unwrap();
        for mode in [PaperMode::Night, PaperMode::Hearth] {
            let dark = for_screen(source.clone(), mode).render(scale, area).unwrap();
            let bg = pixel(&dark, px(10), px(330));
            assert_eq!(bg, mode.page());
            let mut bars = Vec::new();
            for x in [48, 102, 156, 210, 264, 318, 372] {
                let bar = pixel(&dark, px(x), px(330));
                let contrast = (light(bar) + 0.05) / (light(bg) + 0.05);
                assert!(contrast >= 3., "{mode:?} at {x}: {contrast}");
                assert!(!bars.contains(&bar), "bar colors collapsed at {x}");
                bars.push(bar);
                if x == 210 {
                    assert_eq!(bar, pixel(&original, px(x), px(330)));
                } else if x == 264 {
                    assert!(bar[0] > bar[1].max(bar[2]));
                } else {
                    assert!(bar[2] > bar[0].max(bar[1]));
                }
            }
            for y in px(110)..px(170) {
                let start = 4 * (y * dark.width as usize + px(30));
                let row = start..start + 4 * px(360);
                assert_eq!(&dark.pixels[row.clone()], &original.pixels[row]);
            }
        }
    }
}

#[test]
fn small_field_guide_captions_and_links_stay_legible_on_each_paper() {
    let source = drawing(
        b".28 .43 .48 rg BT /F 10 Tf 48 400 Td (FIELD GUIDE) Tj ET \
          .09 .38 .53 rg BT /F 14 Tf 48 320 Td (Return to the basin) Tj ET \
          .34 .41 .48 rg BT /F 10 Tf 48 240 Td (FIELD NOTES) Tj ET",
    );
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 920,
        height: 920,
    };
    let light = |p: &[u8]| Rgb::from_rgb8(p[0], p[1], p[2]).luminance();
    let original = source.render(2., area).unwrap();
    for mode in [PaperMode::Night, PaperMode::Hearth] {
        let dark = for_screen(source.clone(), mode).render(2., area).unwrap();
        for (baseline, rgb) in [
            (120, [71, 109, 122]),
            (280, [23, 97, 135]),
            (440, [86, 104, 122]),
        ] {
            // Use the solid centers of the printed letters, excluding edges.
            let mut count = 0;
            for y in baseline - 24..baseline {
                for x in 96..350 {
                    let src = pixel(&original, x, y);
                    if src[..3].iter().zip(rgb).any(|(p, q)| p.abs_diff(q) > 1) {
                        continue;
                    }
                    let ink = pixel(&dark, x, y);
                    let contrast = (light(ink) + 0.05) / (light(&mode.page()) + 0.05);
                    assert!(
                        contrast >= 4.5,
                        "{mode:?} line {baseline}: {src:?} to {ink:?} at {contrast}"
                    );
                    assert!(ink[2] > ink[0], "the blue tint should remain visible");
                    count += 1;
                }
            }
            assert!(count > 50, "missing letters on line {baseline}");
        }
    }
}
