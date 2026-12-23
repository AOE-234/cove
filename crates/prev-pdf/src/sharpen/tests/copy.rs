//! Discrete PDF figure-copy and vector-diagram tests without native windows or clipboard.
use super::*;

const RGB: &str =
    "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8";
const GRAY: &str = "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8";
const PICTURE: &str = "/XObject << /I 5 0 R >>";
const DRAW: &str = "q 80 0 0 40 10 30 cm /I Do Q";
const RED: [u8; 3] = [231, 22, 6];
const FLOW: &str = "
    0 0 1 rg 20 35 50 30 re f
    0 0 0 RG 70 50 m 122 50 l S
    0 g 122 45 m 130 50 l 122 55 l h f
    0 1 0 rg 130 35 50 30 re f";

fn file(resources: &str, drawing: &str, extra: &str, objects: Vec<Vec<u8>>) -> Vec<u8> {
    let mut contents = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << {resources} >> /Contents 4 0 R {extra} >>"
        )
        .into_bytes(),
        stream("", drawing.as_bytes()),
    ];
    contents.extend(objects);
    assemble_pdf(&contents)
}

fn page(bytes: &[u8]) -> Arc<dyn PageDisplay> {
    MupdfEngine.open_bytes(bytes).unwrap().display(0).unwrap()
}

fn copy(p: &dyn PageDisplay, x: f32, y: f32) -> Bitmap {
    let id = p.image_at(Point::new(x, y)).expect("visible figure");
    p.figure_pixels(id, None).unwrap()
}

fn pixel(b: &Bitmap, x: f32, y: f32) -> [u8; 4] {
    let col = (b.width as f32 * x) as usize;
    let row = (b.height as f32 * y) as usize;
    b.pixels.as_chunks::<4>().0[row * b.width as usize + col]
}

fn half_alpha() -> Vec<u8> {
    (0..128).map(|i| if i % 16 < 8 { 255 } else { 0 }).collect()
}

#[test]
fn copy_raster_stencils_masks_clips_and_stamps() {
    // 1. RGB & JPEG copies exclude neighboring ink and reject clicks on covered ink.
    let raw = RED.repeat(128);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 98)
        .encode(&raw, 16, 8, image::ExtendedColorType::Rgb8)
        .unwrap();
    for object in [
        stream(RGB, &raw),
        stream(&format!("{RGB} /Filter /DCTDecode"), &jpeg),
    ] {
        let p = page(&file(
            PICTURE,
            &format!("{DRAW} 0 1 0 rg 70 30 20 40 re f"),
            "",
            vec![object],
        ));
        let bitmap = copy(&*p, 30., 50.);
        assert!(bitmap.width == bitmap.height * 2 && bitmap.width >= 160);
        assert!(
            bitmap
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[0] > 220 && px[1] < 26 && px[2] < 12 && px[3] == 255)
        );
        assert!(p.image_at(Point::new(80., 50.)).is_none());
    }

    // 2. Form with DefaultRGB keeps distinct edit ordinals from following direct draw.
    let form_pdf = file(
        "/XObject << /F 5 0 R /I 6 0 R >>",
        "q 80 0 0 40 10 30 cm /F Do Q q 80 0 0 40 110 30 cm /I Do Q",
        "",
        vec![
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /ColorSpace << /DefaultRGB [/CalRGB << /WhitePoint [0.9505 1 1.089] >>] >> /XObject << /Inner 6 0 R >> >>",
                b"/Inner Do",
            ),
            stream(RGB, &raw),
        ],
    );
    let p = page(&form_pdf);
    for (x, ord) in [(30., 0), (150., 1)] {
        let id = p.image_at(Point::new(x, 50.)).unwrap();
        assert_eq!(id.ordinal(), ord);
        assert!(pixel(&p.figure_pixels(id, None).unwrap(), 0.5, 0.5)[0] > 180);
    }
    let edits = vec![normal(p.image_at(Point::new(30., 50.)).unwrap())];
    assert!(p.sharpened(&edits).is_ok());
    let out = apply(&form_pdf, &Enhancements::from([(0, edits)]), None).unwrap();
    assert!(page(&out).image_at(Point::new(150., 50.)).is_some());

    // 3. Colored stencil copies accurately without shifting later rewritable ordinals.
    let p = page(&file(
        "/XObject << /S 5 0 R /I 6 0 R >>",
        "q 0 0.25 0 rg 80 0 0 40 10 30 cm /S Do Q q 80 0 0 40 110 30 cm /I Do Q",
        "",
        vec![
            stream(
                "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ImageMask true /BitsPerComponent 1",
                &[0_u8, 255].repeat(8),
            ),
            stream(RGB, &raw),
        ],
    ));
    let mask = copy(&*p, 22., 50.);
    assert!(mask.width >= 160);
    let ink = pixel(&mask, 0.15, 0.5);
    let page_ink = p
        .render(
            2.,
            PixelRect {
                x: 44,
                y: 100,
                width: 1,
                height: 1,
            },
        )
        .unwrap();
    for (&ch, &actual) in ink[..3].iter().zip(&page_ink.pixels[..3]) {
        let on_paper =
            (u16::from(ch) * u16::from(ink[3]) + 255 * u16::from(255 - ink[3]) + 127) / 255;
        assert!(
            on_paper.abs_diff(u16::from(actual)) <= 2,
            "{ink:?} vs {:?}",
            page_ink.pixels
        );
    }
    assert!(ink[0] < 5 && (58..=67).contains(&ink[1]) && ink[3] >= 254);
    assert!(!p.image_at(Point::new(22., 50.)).unwrap().can_sharpen());
    assert_eq!(pixel(&mask, 0.85, 0.5)[3], 0);
    assert_eq!(hit(&*p, 130., 50.), Some(0));
    assert!(p.image_at(Point::new(65., 50.)).is_some());

    // 4. Soft-masked ink & color-key mask omit the page background.
    let alpha = half_alpha();
    for images in [
        vec![
            stream(&format!("{GRAY} /SMask 6 0 R"), &[0; 128]),
            stream(GRAY, &alpha),
        ],
        vec![stream(
            &format!("{GRAY} /Mask [255 255]"),
            &alpha.iter().map(|v| 255 - v).collect::<Vec<_>>(),
        )],
    ] {
        let p = page(&file(
            PICTURE,
            &format!("0 0 1 rg 0 0 200 100 re f {DRAW}"),
            "",
            images,
        ));
        let bitmap = copy(&*p, 23., 50.);
        assert_eq!(pixel(&bitmap, 0.15, 0.5), [0, 0, 0, 255]);
        assert_eq!(pixel(&bitmap, 0.85, 0.5)[3], 0);
    }

    // 5. Group Luminosity & Alpha soft masks copy in actual ink color and drop overlapping artwork.
    for kind in ["Luminosity", "Alpha"] {
        let p = page(&file(
            "/ExtGState << /Graphics 5 0 R >>",
            "q /Graphics gs 0 0.25 0 rg 10 30 80 40 re f Q 0 0 1 rg 64 30 20 40 re f",
            "",
            vec![
                format!("<< /Type /ExtGState /SMask << /S /{kind} /G 6 0 R >> >>").into_bytes(),
                stream(
                    "/Type /XObject /Subtype /Form /BBox [10 30 90 70] /Group << /S /Transparency /CS /DeviceGray >> /Resources << /XObject << /I 7 0 R >> >>",
                    DRAW.as_bytes(),
                ),
                stream(&format!("{GRAY} /SMask 8 0 R"), &[255; 128]),
                stream(GRAY, &alpha),
            ],
        ));
        let src = render(&*p, 23, 50, 1, 1);
        assert!(src.pixels[0] < 10 && src.pixels[1] > 50, "{kind}");
        let bitmap = copy(&*p, 23., 50.);
        let ink = pixel(&bitmap, 0.15, 0.5);
        assert!(!p.image_at(Point::new(23., 50.)).unwrap().can_sharpen());
        assert!(
            ink[0] < 5 && (58..=67).contains(&ink[1]) && ink[3] == 255,
            "{kind} {ink:?}"
        );
        assert_eq!(pixel(&bitmap, 0.85, 0.5)[3], 0);
    }

    // 6. Real clip with rotation/scale + grade stamp exclusion.
    let clipped = page(&file(
        PICTURE,
        "q 70 30 20 40 re W n 0 80 -40 0 90 10 cm /I Do Q",
        "",
        vec![stream(RGB, &raw)],
    ));
    assert!(clipped.image_at(Point::new(65., 50.)).is_none());
    let bitmap = copy(&*clipped, 80., 50.);
    assert_eq!((bitmap.width, bitmap.height), (40, 80));
    assert_eq!(pixel(&bitmap, 0.5, 0.5), [231, 22, 6, 255]);

    let stamped = page(&file(
        PICTURE,
        DRAW,
        "/Annots [6 0 R]",
        vec![
            stream(RGB, &raw),
            b"<< /Type /Annot /Subtype /Stamp /Rect [110 30 190 70] /AP << /N 7 0 R >> >>".to_vec(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 80 40] /Resources << /XObject << /I 5 0 R >> >>",
                b"q 80 0 0 40 0 0 cm /I Do Q",
            ),
        ],
    ));
    assert!(stamped.image_at(Point::new(30., 50.)).is_some());
    assert!(render(&*stamped, 140, 50, 1, 1).pixels[1] < 30);
    assert!(stamped.image_at(Point::new(140., 50.)).is_none());

    // 7. Separate mask plane is applied once even across an intervening clip.
    use mupdf::{ColorParams, Colorspace, Device, Path, Pixmap, Rect};
    let mut colors = Pixmap::new_with_w_h(&Colorspace::device_rgb(), 16, 8, false).unwrap();
    colors.clear_with(0).unwrap();
    let mut coverage = Pixmap::new_alpha(16, 8).unwrap();
    coverage.samples_mut().fill(128);
    let image = mupdf::Image::from_samples(&colors, Some(&coverage)).unwrap();
    let (placement, area) = (
        mupdf::Matrix::new_scale(80., 40.),
        Rect::new(0., 0., 80., 40.),
    );
    for clipped_mask in [false, true] {
        let record = Device::recording(area).unwrap();
        if clipped_mask {
            record
                .clip_image_mask(&image.mask().unwrap(), &placement)
                .unwrap();
            let mut path = Path::new().unwrap();
            path.rect(0., 0., 80., 40.).unwrap();
            record
                .clip_path(&path, false, &mupdf::Matrix::IDENTITY)
                .unwrap();
            record
                .fill_path(
                    &path,
                    false,
                    &mupdf::Matrix::IDENTITY,
                    &Colorspace::device_rgb(),
                    &[0.; 3],
                    0.1,
                    ColorParams::default(),
                )
                .unwrap();
            record.pop_clip().unwrap();
        }
        record
            .fill_image(&image, &placement, 1., ColorParams::default())
            .unwrap();
        if clipped_mask {
            record.pop_clip().unwrap();
        }
        let list = record.finish_recording().unwrap();
        let found = figure_at(&list, area, Point::new(32., 18.), &Default::default(), None);
        let Some(Figure::Image(id)) = found else {
            panic!("no picture there")
        };
        let ink = pixel(&replay::pixels(&list, area, id, None).unwrap(), 0.5, 0.5);
        assert!(ink[3].abs_diff(128) <= 2, "{clipped_mask} {ink:?}");
    }
}

#[test]
fn drawn_diagrams_hit_testing_exclusions_transforms_and_arrows() {
    use crate::engine::Figure;

    // 1. Flow diagram includes both nodes, arrow, and gap while excluding annotations and outside text.
    let p = page(&file(
        "/Font << /F 5 0 R >>",
        &format!(
            "1 g 0 0 200 100 re f 1 0 0 rg BT /F 11 Tf 14 85 Td (Heading) Tj ET
            {FLOW} 0 g BT /F 10 Tf 32 47 Td (One) Tj 110 0 Td (Two) Tj ET
            1 0 0 rg BT /F 10 Tf 10 14 Td (Outside this figure) Tj ET"
        ),
        "/Annots [6 0 R]",
        vec![
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            b"<< /Type /Annot /Subtype /Square /Rect [80 38 100 62] /AP << /N 7 0 R >> >>".to_vec(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 20 24]",
                b"1 0 0 rg 0 0 20 24 re f",
            ),
        ],
    ));
    let text = p.text().unwrap();
    let id = p.figure_at(Point::new(36., 50.), Some(&text)).unwrap();
    assert!(matches!(id, Figure::Diagram(_)));
    for (x, y) in [
        (20., 35.),
        (115., 50.),
        (125., 49.),
        (90., 40.),
        (170., 53.),
    ] {
        assert_eq!(p.figure_at(Point::new(x, y), None), Some(id));
    }
    for y in [15., 86.] {
        assert_eq!(p.figure_at(Point::new(36., y), None), None);
    }
    assert_eq!(
        pixel(&render(&*p, 0, 0, 200, 100), 0.45, 0.45),
        [255, 0, 0, 255]
    );
    let b = id.pixels(&*p, &[]).unwrap();
    assert_eq!((b.width, b.height), (500, 110));
    assert_eq!(pixel(&b, 0.05, 0.25), [0, 0, 255, 255]);
    assert_eq!(pixel(&b, 0.95, 0.75), [0, 255, 0, 255]);
    assert_eq!(pixel(&b, 0.5, 0.5), [0, 0, 0, 255]);
    assert!(
        !b.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 150 && px[1] < 50 && px[2] < 50)
    );
    for side in [0..150, 350..490] {
        assert!((30..75).any(|y| {
            side.clone()
                .any(|x| b.pixels.as_chunks::<4>().0[y * 500 + x] == [0, 0, 0, 255])
        }));
    }

    // 2. Backgrounds, borders, ruled tables, check marks, dense grids, and 1pt clips are ignored.
    for marks in [
        String::new(),
        "0.9 g 0 0 200 100 re f 3 3 194 94 re S".into(),
        "20 30 160 40 re S 100 30 m 100 70 l 20 50 m 180 50 l S".into(),
        "20 30 40 20 re 60 30 40 20 re 100 30 40 20 re 20 50 40 20 re 60 50 40 20 re 100 50 40 20 re S".into(),
        format!("{} {FLOW}", "10 20 m 180 20 l S ".repeat(2000)),
        format!("q 0 0 1 1 re W n {FLOW} Q"),
    ] {
        let p = page(&file(
            "/Font << /F 5 0 R >>",
            &format!("{marks} 0 g BT /F 12 Tf 20 80 Td (Heading) Tj 0 -30 Td (Plain paragraph of text.) Tj ET"),
            "",
            vec![b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec()],
        ));
        let text = p.text().unwrap();
        for pt in [Point::new(30., 20.), Point::new(30., 50.), Point::new(100., 50.)] {
            assert_eq!(p.figure_at(pt, Some(&text)), None, "{pt:?} {}", &marks[..marks.len().min(70)]);
        }
    }
    let checked_table = page(&file(
        "",
        "20 30 50 20 re 70 30 50 20 re 120 30 50 20 re S
         20 50 50 20 re 70 50 50 20 re 120 50 50 20 re S
         24 42 m 28 36 l 37 46 l S",
        "",
        vec![],
    ));
    assert_eq!(checked_table.figure_at(Point::new(30., 58.), None), None);

    // 3. Transformed form respects rotation and keeps embedded raster priority.
    let rot = page(&file(
        "/XObject << /I 5 0 R /D 6 0 R >>",
        "q .8 0 0 .8 20 10 cm /D Do Q q 16 0 0 8 42 46 cm /I Do Q",
        "/Rotate 90",
        vec![
            stream(RGB, &RED.repeat(128)),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 200 100]",
                FLOW.as_bytes(),
            ),
        ],
    ));
    assert!(
        matches!(rot.figure_at(Point::new(50., 50.), None), Some(Figure::Image(i)) if i.can_sharpen())
    );
    let diag = rot.figure_at(Point::new(50., 145.), None).unwrap();
    assert!(matches!(diag, Figure::Diagram(_)));
    let b = diag.pixels(&*rot, &[]).unwrap();
    assert!(b.height > 3 * b.width && pixel(&b, 0.5, 0.85) == [0, 255, 0, 255]);

    // 4. Line, filled polygon, and cubic-curve arrows join multi-box paths into one diagram.
    for arrow in [
        "70 50 m 130 50 l S",
        "70 48 m 112 48 l 112 42 l 130 50 l 112 58 l 112 52 l 70 52 l h f",
        "70 50 m 90 60 110 40 130 50 c S",
    ] {
        let p = page(&file(
            "",
            &format!("20 35 50 30 re 130 35 50 30 re S {arrow}"),
            "",
            vec![],
        ));
        let fig = p.figure_at(Point::new(50., 50.), None);
        assert!(matches!(fig, Some(Figure::Diagram(_))), "{arrow}");
        assert_eq!(p.figure_at(Point::new(140., 50.), None), fig);
    }
}

#[test]
#[ignore = "run on an idle machine with the project exclusive build lock"]
fn drawn_diagram_dense_page_click_cost() {
    use std::time::Instant;
    let bytes = file("", &"10 20 m 180 20 l S ".repeat(2000), "", vec![]);
    let at = Point::new(100., 50.);
    let mut times = [Vec::new(), Vec::new(), Vec::new()];
    for i in 0..51 {
        let p = page(&bytes);
        let measure = |kind: usize| {
            let start = Instant::now();
            assert!(if kind == 0 {
                p.image_at(at).is_none()
            } else {
                p.figure_at(at, None).is_none()
            });
            start.elapsed()
        };
        for kind in if i % 2 == 0 { [0, 1, 2] } else { [1, 2, 0] } {
            times[kind].push(measure(kind));
        }
    }
    for (name, mut samples) in [
        "raster search",
        "first figure search",
        "repeat figure search",
    ]
    .into_iter()
    .zip(times)
    {
        samples.sort();
        eprintln!(
            "{name}, 2000 rules, 51 samples: median {:?}, p95 {:?}",
            samples[25], samples[48]
        );
    }
}
