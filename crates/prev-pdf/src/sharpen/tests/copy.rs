//! Discrete PDF drawing operations, including ones MuPDF never passes to
//! the image-rewrite filter. No Mac window or system clipboard is involved.
use super::*;

fn file(resources: &str, drawing: &str, extra: &str, objects: Vec<Vec<u8>>) -> Vec<u8> {
    let mut contents = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << {resources} >> /Contents 4 0 R {extra} >>").into_bytes(),
        stream("", drawing.as_bytes()),
    ];
    contents.extend(objects);
    assemble_pdf(&contents)
}

const RGB: &str =
    "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8";
const GRAY: &str = "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8";
const PICTURE: &str = "/XObject << /I 5 0 R >>";
const DRAW: &str = "q 80 0 0 40 10 30 cm /I Do Q";
const RED: [u8; 3] = [231, 22, 6];

fn page(bytes: &[u8]) -> Arc<dyn PageDisplay> {
    MupdfEngine.open_bytes(bytes).unwrap().display(0).unwrap()
}

fn copy(p: &dyn PageDisplay, x: f32, y: f32) -> Bitmap {
    let id = p
        .image_at(Point::new(x, y))
        .expect("visible figure at requested point");
    p.figure_pixels(id, None).unwrap()
}

fn pixel(b: &Bitmap, x: f32, y: f32) -> [u8; 4] {
    let col = (b.width as f32 * x) as usize;
    let row = (b.height as f32 * y) as usize;
    b.pixels.as_chunks::<4>().0[row * b.width as usize + col]
}

#[test]
fn copy_rgb_and_jpeg_at_readable_resolution_excludes_all_neighboring_ink() {
    let raw = RED.repeat(128);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 98)
        .encode(&raw, 16, 8, image::ExtendedColorType::Rgb8)
        .unwrap();
    for object in [
        stream(RGB, &raw),
        stream(&format!("{RGB} /Filter /DCTDecode"), &jpeg),
    ] {
        let bytes = file(
            PICTURE,
            &format!("{DRAW} 0 1 0 rg 70 30 20 40 re f"),
            "",
            vec![object],
        );
        let p = page(&bytes);
        let bitmap = copy(&*p, 30., 50.);
        assert_eq!(bitmap.width, bitmap.height * 2);
        assert!(bitmap.width >= 160);
        assert!(
            bitmap
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] > 220 && pixel[1] < 26 && pixel[2] < 12 && pixel[3] == 255)
        );
        assert!(
            p.image_at(Point::new(80., 50.)).is_none(),
            "covered ink cannot be clicked"
        );
    }
}

#[test]
fn copy_form_with_default_rgb_and_next_invocation_keeps_distinct_edit_ordinals() {
    let bytes = file(
        "/XObject << /F 5 0 R /I 6 0 R >>",
        "q 80 0 0 40 10 30 cm /F Do Q q 80 0 0 40 110 30 cm /I Do Q",
        "",
        vec![
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /ColorSpace << /DefaultRGB [/CalRGB << /WhitePoint [0.9505 1 1.089] >>] >> /XObject << /Inner 6 0 R >> >>",
                b"/Inner Do",
            ),
            stream(RGB, &RED.repeat(128)),
        ],
    );
    let p = page(&bytes);
    for (x, ordinal) in [(30., 0), (150., 1)] {
        let id = p
            .image_at(Point::new(x, 50.))
            .expect("color changes are not page boundaries");
        assert_eq!(id.ordinal(), ordinal);
        let bitmap = p.figure_pixels(id, None).unwrap();
        assert!(pixel(&bitmap, 0.5, 0.5)[0] > 180);
    }
    let id = p.image_at(Point::new(30., 50.)).unwrap();
    let changes = vec![Enhancement {
        image: id,
        strength: Strength::Normal,
    }];
    assert!(p.sharpened(&changes).is_ok());
    let out = apply(&bytes, &Enhancements::from([(0, changes)]), None).unwrap();
    assert!(page(&out).image_at(Point::new(150., 50.)).is_some());
}

#[test]
fn copy_colored_stencil_without_treating_it_as_a_rewritable_image() {
    let bytes = file(
        "/XObject << /S 5 0 R /I 6 0 R >>",
        "q 0 0.25 0 rg 80 0 0 40 10 30 cm /S Do Q q 80 0 0 40 110 30 cm /I Do Q",
        "",
        vec![
            stream(
                "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ImageMask true /BitsPerComponent 1",
                &[0_u8, 255].repeat(8),
            ),
            stream(RGB, &RED.repeat(128)),
        ],
    );
    let p = page(&bytes);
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
    // The mask interpolator rounds full coverage to 254 on some builds.
    // Compare what the reader paints on paper, including that last level.
    for (channel, actual) in ink[..3].iter().zip(&page_ink.pixels[..3]) {
        let on_paper =
            (u16::from(*channel) * u16::from(ink[3]) + 255 * u16::from(255 - ink[3]) + 127) / 255;
        assert!(
            on_paper.abs_diff(u16::from(*actual)) <= 2,
            "{ink:?} vs {:?}",
            page_ink.pixels
        );
    }
    assert!(
        ink[0] < 5 && (58..=67).contains(&ink[1]) && ink[3] >= 254,
        "{ink:?}"
    );
    assert!(!p.image_at(Point::new(22., 50.)).unwrap().can_sharpen());
    assert_eq!(pixel(&mask, 0.85, 0.5)[3], 0);
    assert_eq!(
        hit(&*p, 130., 50.),
        Some(0),
        "a stencil cannot shift a later edit onto its neighbor"
    );
    assert!(
        p.image_at(Point::new(65., 50.)).is_some(),
        "transparent gap in the stencil"
    );
}

#[test]
fn copy_soft_masked_ink_and_a_color_key_without_the_background() {
    let alpha: Vec<_> = (0..128).map(|i| if i % 16 < 8 { 255 } else { 0 }).collect();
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
}

#[test]
fn copy_group_luminosity_and_alpha_masks_in_the_actual_ink_color() {
    for mask in ["Luminosity", "Alpha"] {
        let bytes = file(
            "/ExtGState << /Graphics 5 0 R >>",
            "q /Graphics gs 0 0.25 0 rg 10 30 80 40 re f Q 0 0 1 rg 64 30 20 40 re f",
            "",
            vec![
                format!("<< /Type /ExtGState /SMask << /S /{mask} /G 6 0 R >> >>").into_bytes(),
                stream(
                    "/Type /XObject /Subtype /Form /BBox [10 30 90 70] /Group << /S /Transparency /CS /DeviceGray >> /Resources << /XObject << /I 7 0 R >> >>",
                    DRAW.as_bytes(),
                ),
                stream(&format!("{GRAY} /SMask 8 0 R"), &[255; 128]),
                stream(
                    GRAY,
                    &(0..128)
                        .map(|i| if i % 16 < 8 { 255 } else { 0 })
                        .collect::<Vec<_>>(),
                ),
            ],
        );
        let p = page(&bytes);
        let source = render(&*p, 23, 50, 1, 1);
        assert!(
            source.pixels[0] < 10 && source.pixels[1] > 50,
            "{mask} fixture needs painted ink"
        );
        let bitmap = copy(&*p, 23., 50.);
        let ink = pixel(&bitmap, 0.15, 0.5);
        assert!(!p.image_at(Point::new(23., 50.)).unwrap().can_sharpen());
        assert!(
            ink[0] < 5 && (58..=67).contains(&ink[1]) && ink[3] == 255,
            "{mask} {ink:?}"
        );
        assert_eq!(
            pixel(&bitmap, 0.85, 0.5)[3],
            0,
            "unrelated overlapping artwork must stay out"
        );
    }
}

#[test]
fn copy_obeys_a_real_clip_with_rotation_and_scale() {
    let bytes = file(
        PICTURE,
        "q 70 30 20 40 re W n 0 80 -40 0 90 10 cm /I Do Q",
        "",
        vec![stream(RGB, &RED.repeat(128))],
    );
    let p = page(&bytes);
    assert!(p.image_at(Point::new(65., 50.)).is_none());
    let bitmap = copy(&*p, 80., 50.);
    assert_eq!((bitmap.width, bitmap.height), (40, 80));
    assert_eq!(pixel(&bitmap, 0.5, 0.5), [231, 22, 6, 255]);
}

#[test]
fn copy_does_not_turn_a_grade_stamp_into_a_page_figure() {
    let bytes = file(
        PICTURE,
        DRAW,
        "/Annots [6 0 R]",
        vec![
            stream(RGB, &RED.repeat(128)),
            b"<< /Type /Annot /Subtype /Stamp /Rect [110 30 190 70] /AP << /N 7 0 R >> >>".to_vec(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 80 40] /Resources << /XObject << /I 5 0 R >> >>",
                b"q 80 0 0 40 0 0 cm /I Do Q",
            ),
        ],
    );
    let p = page(&bytes);
    assert!(p.image_at(Point::new(30., 50.)).is_some());
    assert!(render(&*p, 140, 50, 1, 1).pixels[1] < 30);
    assert!(p.image_at(Point::new(140., 50.)).is_none());
}

#[test]
fn a_separate_mask_plane_is_applied_exactly_once_even_across_an_intervening_clip() {
    use mupdf::{ColorParams, Colorspace, Device, Path, Pixmap, Rect};
    let mut colors = Pixmap::new_with_w_h(&Colorspace::device_rgb(), 16, 8, false).unwrap();
    colors.clear_with(0).unwrap();
    let mut coverage = Pixmap::new_alpha(16, 8).unwrap();
    coverage.samples_mut().fill(128);
    let image = mupdf::Image::from_samples(&colors, Some(&coverage)).unwrap();
    let placement = mupdf::Matrix::new_scale(80., 40.);
    let area = Rect::new(0., 0., 80., 40.);
    for clipped in [false, true] {
        let record = Device::recording(area).unwrap();
        if clipped {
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
        if clipped {
            record.pop_clip().unwrap();
        }
        let list = record.finish_recording().unwrap();
        let id = replay::hit(&list, area, Point::new(32., 18.)).unwrap();
        let rgba = replay::pixels(&list, area, id, None).unwrap();
        let ink = pixel(&rgba, 0.5, 0.5);
        assert!(
            ink[3].abs_diff(128) <= 2,
            "mask already in stream {clipped}, {ink:?}"
        );
    }
}
