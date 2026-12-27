#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
use super::*;
use crate::{
    engine::{Bitmap, Engine, Figure, PageDisplay},
    geometry::{PixelRect, Point},
    mupdf_engine::MupdfEngine,
};
use std::sync::Arc;

#[path = "../../tests/common/mod.rs"]
mod fixtures;
use fixtures::{assemble_pdf, stream_object as stream};

const CONTENT: &str = "BT /F 14 Tf 20 370 Td (Chemistry) Tj ET q 440 0 0 160 20 192 cm /Im Do Q q 440 0 0 160 20 12 cm /Im Do Q";
const OUTLINE_H: &[u8] =
    b"700 0 0 0 700 800 d1 0 0 120 800 re 500 0 120 800 re 120 300 380 100 re f";

fn sample(extra: &str, content: &str, mask: bool) -> Vec<u8> {
    sample_with_ink(extra, content, mask, false)
}

fn sample_with_ink(extra: &str, content: &str, mask: bool, ink: bool) -> Vec<u8> {
    let marks = if ink { "15 0 R 16 0 R" } else { "" };
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 400] {extra} /Resources << /Font << /F 4 0 R >> /XObject << /Im 6 0 R /Fm 10 0 R >> >> /Contents 5 0 R /Annots [8 0 R 11 0 R 14 0 R {marks}] >>"
    );
    let data = diagram();
    let mask_entry = if mask { "/SMask 9 0 R" } else { "" };
    let image = format!(
        "/Type /XObject /Subtype /Image /Width 440 /Height 160 /ColorSpace /DeviceRGB /BitsPerComponent 8 {mask_entry}"
    );
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [11 0 R] /DA (/F 10 Tf 0 g) /DR << /Font << /F 4 0 R >> >> >> /Outlines 12 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 7 0 R] /Count 2 >>".to_vec(),
        page.into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream("", content.as_bytes()),
        stream(&image, &data),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 400] /Resources << /Font << /F 4 0 R >> /XObject << /Im 6 0 R /Fm 10 0 R >> >> /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Annot /Subtype /Text /Rect [462 365 478 381] /Contents (Grade A) /NM (a1) >>".to_vec(),
        stream("/Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", &[0, 255]),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /XObject << /Im 6 0 R >> >>", b"/Im Do"),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (Student) /Rect [180 364 300 380] /P 3 0 R /F 4 >>".to_vec(),
        b"<< /Type /Outlines /First 13 0 R /Last 13 0 R /Count 1 >>".to_vec(),
        b"<< /Title (Reactions) /Parent 12 0 R /Dest [3 0 R /Fit] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [20 360 100 380] /Border [0 0 0] /Dest [7 0 R /Fit] >>".to_vec(),
    ];
    if ink {
        for name in ["one", "two"] {
            objects.push(
                format!(
                    "<< /Type /Annot /Subtype /Ink /NM ({name}) /Rect [10 10 90 90] /InkList [[12 12 88 88]] /AP << /N 17 0 R >> >>"
                )
                .into_bytes(),
            );
        }
        objects.push(stream(
            "/Type /XObject /Subtype /Form /BBox [10 10 90 90]",
            b"12 12 m 88 88 l S\n",
        ));
    }
    assemble_pdf(&objects)
}

fn diagram() -> Vec<u8> {
    let drawn = image::RgbImage::from_raw(440, 160, drawn()).unwrap();
    image::imageops::blur(&drawn, 1.25).into_raw()
}

fn drawn() -> Vec<u8> {
    let vector = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 440 160] /Resources << /Font << /F 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream(
            "",
            b"0.98 0.97 0.94 rg 0 0 440 160 re f 0.12 0.14 0.18 RG 0.12 0.14 0.18 rg 2 w 1 j
            24 60 m 24 100 l 59 120 l 94 100 l 94 60 l 59 40 l h S
            30 64 m 30 96 l 59 113 m 88 96 l 59 47 m 88 64 l 94 100 m 123 117 l S
            0.72 0.1 0.16 rg BT /F 19 Tf 125 111 Td (OH) Tj ET
            0.12 0.14 0.18 rg 1.5 w 164 80 m 259 80 l 248 86 m 259 80 l 248 74 l S
            BT /F 17 Tf 189 95 Td (NaOH) Tj ET
            284 60 m 284 100 l 319 120 l 354 100 l 354 60 l 319 40 l h S
            290 64 m 290 96 l 319 113 m 348 96 l 319 47 m 348 64 l 354 100 m 383 117 l S
            0.72 0.1 0.16 rg BT /F 19 Tf 385 111 Td (O) Tj /F 14 Tf 4 Ts (-) Tj ET
            0.12 0.14 0.18 rg BT /F 16 Tf 196 46 Td (H) Tj /F 11 Tf -4 Ts (2) Tj /F 16 Tf 0 Ts (O) Tj ET",
        ),
    ]);
    let doc = MupdfEngine.open_bytes(&vector).unwrap();
    render(&*doc.display(0).unwrap(), 0, 0, 440, 160)
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p[..3].iter().copied())
        .collect()
}

fn render(page: &dyn PageDisplay, x: i32, y: i32, width: u32, height: u32) -> Bitmap {
    page.render(
        1.,
        PixelRect {
            x,
            y,
            width,
            height,
        },
    )
    .unwrap()
}

fn energy(rgb: &[u8], channels: usize) -> u64 {
    rgb.chunks_exact(440 * channels)
        .map(|row| {
            (1..440)
                .map(|x| {
                    let i = x * channels;
                    i64::from(i32::from(row[i + 1]) - i32::from(row[i + 1 - channels])).pow(2)
                        as u64
                })
                .sum::<u64>()
        })
        .sum()
}

fn with(strength: Strength) -> Settings {
    Settings {
        strength,
        ..Default::default()
    }
}

fn normal(image: ImageId) -> Enhancement {
    Enhancement {
        image,
        settings: Settings::default(),
    }
}

/// The picture a click at a point takes.
trait ImageAt {
    fn image_at(&self, point: Point) -> Option<ImageId>;
}

impl ImageAt for dyn PageDisplay + '_ {
    fn image_at(&self, point: Point) -> Option<ImageId> {
        match self.figure_at(point, None)? {
            Figure::Image(id) => Some(id),
            Figure::Diagram(_) => None,
        }
    }
}

#[track_caller]
fn enhancement_at(page: &dyn PageDisplay, x: f32, y: f32, strength: Strength) -> Enhancement {
    let image = page
        .image_at(Point::new(x, y))
        .unwrap_or_else(|| panic!("no image at ({x}, {y})"));
    Enhancement {
        image,
        settings: with(strength),
    }
}

fn hit(page: &dyn PageDisplay, x: f32, y: f32) -> Option<usize> {
    page.image_at(Point::new(x, y)).map(|id| id.ordinal)
}

fn open_display(bytes: &[u8]) -> Arc<dyn PageDisplay> {
    MupdfEngine.open_bytes(bytes).unwrap().display(0).unwrap()
}

fn apply_page0(bytes: &[u8], edits: Vec<Enhancement>) -> Vec<u8> {
    apply(bytes, &Enhancements::from([(0, edits)]), None).unwrap()
}

fn write_enhanced_copy(source: &std::path::Path, target: &std::path::Path, map: Enhancements) {
    let dest = target.to_path_buf();
    let (handle, opened) =
        crate::worker::DocumentHandle::open(Arc::new(MupdfEngine), source.to_path_buf());
    futures::executor::block_on(opened).unwrap().unwrap();
    futures::executor::block_on(handle.enhanced_copy(
        map,
        Box::new(move |data, check| {
            check(data).unwrap();
            std::fs::write(&dest, data).unwrap();
            Ok(())
        }),
    ))
    .unwrap()
    .unwrap();
}

fn masked_lines() -> Vec<u8> {
    let mut alpha = vec![0; 128 * 64];
    for row in alpha.as_chunks_mut::<128>().0.iter_mut().take(55).skip(10) {
        for x in [20, 24, 44, 83] {
            row[x] = 91;
            row[x + 1] = 102;
        }
    }
    for y in [18, 24] {
        for x in [62, 68] {
            alpha[y * 128 + x] = 170;
            alpha[y * 128 + x + 1] = 145;
            alpha[(y + 1) * 128 + x] = 120;
        }
    }
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 112] /Resources << /XObject << /Im 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        stream("/Type /XObject /Subtype /Image /Width 128 /Height 64 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R", &vec![0; 128 * 64 * 3]),
        stream("", b"0.85 0.95 1 rg 0 0 100 112 re f q 96 0 0 48 2 60 cm /Im Do Q q 96 0 0 48 2 4 cm /Im Do Q 1 0 0 rg 60 80 10 7 re f"),
        stream("/Type /XObject /Subtype /Image /Width 128 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8", &alpha),
    ])
}

fn type3_over_figure(glyph: &[u8], inherit: bool) -> Vec<u8> {
    let resources = if inherit { "" } else { "/Resources << >>" };
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 80] /Resources << /Font << /F 4 0 R >> /XObject << /Im1 7 0 R >> >> /Contents 5 0 R >>".to_vec(),
        format!("<< /Type /Font /Subtype /Type3 /FontBBox [0 0 700 800] /FontMatrix [.001 0 0 .001 0 0] /CharProcs << /H 6 0 R >> /Encoding << /Type /Encoding /Differences [72 /H] >> /FirstChar 72 /LastChar 72 /Widths [700] {resources} >>").into_bytes(),
        stream("", b"BT /F 20 Tf 10 51 Td (HHH) Tj ET q 48 0 0 20 10 10 cm /Im1 Do Q"),
        stream("", glyph),
        stream("/Type /XObject /Subtype /Image /Width 32 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8", &[255, 210, 83, 230].repeat(128)),
    ])
}

#[test]
fn sharpen_brings_a_blurred_formula_back_without_halos_or_noise() {
    let truth = drawn();
    let mut blurred = diagram();
    // The last bit of a scan is never quite still.
    for (i, p) in (blurred.as_chunks_mut::<3>().0.iter_mut())
        .take(440 * 10)
        .enumerate()
    {
        p.fill(246 + (i % 3) as u8);
    }
    let below = 440 * 12 * 3;
    // Colour counts too: a red OH that comes back dark is not restored.
    let error = |rgb: &[u8]| -> u64 {
        rgb[below..]
            .iter()
            .zip(&truth[below..])
            .map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2))
            .sum()
    };
    let mut previous = energy(&blurred, 3);
    for strength in [Strength::Standard, Strength::Strong] {
        let result = prev_sharpen::restore::<3>(
            &blurred,
            440,
            1,
            with(strength),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let next = energy(&result, 3);
        assert!(next > previous, "{strength:?} is no crisper");
        previous = next;
        assert!(
            error(&result) * 2 < error(&blurred),
            "{strength:?}: {} of {}",
            error(&result),
            error(&blurred)
        );
        let still = 440 * 8 * 3;
        assert!(energy(&result[..still], 3) <= energy(&blurred[..still], 3));
        // No outline lighter than the paper or darker than the ink.
        for (channel, paper) in [(0, 250_u16), (1, 247), (2, 240)] {
            let lightest = result.iter().skip(below + channel).step_by(3).max();
            let lightest = u16::from(*lightest.unwrap());
            assert!(
                strength == Strength::Strong || lightest <= paper + 8,
                "{lightest}"
            );
        }
    }
}

#[test]
fn sharpen_hit_testing_clips_transforms_and_transparent_gaps() {
    let check_hits = |page: &dyn PageDisplay, pts: &[(f32, f32, Option<usize>)]| {
        for &(x, y, want) in pts {
            assert_eq!(hit(page, x, y), want, "({x}, {y})");
        }
    };
    check_hits(
        &*open_display(&sample(
            "",
            "q 120 0 0 120 20 100 cm /Im Do Q q 90 100 60 60 re W n 120 0 0 120 60 100 cm /Im Do Q 1 g 30 110 20 20 re f BT /F 15 Tf 200 320 Td (Text) Tj ET",
            false,
        )),
        &[
            (22., 220., Some(0)),
            (110., 260., Some(1)),
            (65., 260., Some(0)),
            (40., 280., None),
            (210., 75., None),
            (380., 180., None),
        ],
    );
    let rot = open_display(&sample(
        "/CropBox [10 50 450 330] /Rotate 90",
        "q 120 0 0 60 40 200 cm /Im Do Q",
        false,
    ));
    check_hits(
        &*rot,
        &[(180., 60., Some(0)), (90., 190., None), (-1., 10., None)],
    );
    let rotated = rot
        .figure_pixels(rot.image_at(Point::new(180., 60.)).unwrap(), &[])
        .unwrap();
    assert_eq!((rotated.width, rotated.height), (160, 440));

    check_hits(
        &*open_display(&sample("", "q 100 50 -50 100 100 100 cm /Im Do Q", false)),
        &[(125., 225., Some(0)), (52., 299., None)],
    );
    check_hits(
        &*open_display(&sample("", "q 200 0 0 160 10 50 cm /Im Do Q", true)),
        &[(25., 250., Some(0)), (195., 250., Some(0))],
    );
    check_hits(
        &*open_display(&masked_lines()),
        &[
            (29., 22., Some(0)),
            (29., 55., None),
            (1., 22., None),
            (65., 29., None),
        ],
    );
    check_hits(
        &*open_display(&sample(
            "",
            "q 200 0 0 160 10 50 cm /Im Do Q q 65 50 180 160 re W n 200 0 0 160 60 50 cm /Im Do Q",
            true,
        )),
        &[
            (63., 250., Some(0)),
            (70., 250., Some(1)),
            (145., 250., Some(0)),
            (180., 250., Some(1)),
            (250., 250., None),
        ],
    );
}

#[test]
fn sharpen_preserves_unrelated_streams_inline_images_and_idle_cache() {
    // 1. Rounded coordinates, strings, and comments stay verbatim while only targeted use changes.
    let prefix = "q .23999999 0 0 .23999999 0 0 cm 3.125 0 0 3.125 0 0 cm\n\
                  BT /F 14 Tf 20.000019 370 Td (/Im Do) Tj ET Q\n% /Im Do\n";
    let content = format!(
        "{prefix}q 440 0 0 160 20 192 cm /Im Do Q\n\
         q 440 0 0 160 20 12 cm /Im Do Q"
    );
    for resource in ["/Im", "/Fm"] {
        let program = content.replace("/Im", resource);
        let original = sample("", &program, false);
        let page = open_display(&original);
        let edit = enhancement_at(&*page, 70., 290., Strength::Standard);
        assert_eq!(edit.image.ordinal, 1);
        let saved = apply_page0(&original, vec![edit]);
        let copy = mupdf::pdf::PdfDocument::from_bytes(&saved).unwrap();
        let contents = |i| {
            copy.load_pdf_page(i)
                .unwrap()
                .contents()
                .unwrap()
                .unwrap()
                .read_stream()
                .unwrap()
        };
        assert_eq!(contents(1), program.as_bytes());
        assert!(
            String::from_utf8(contents(0))
                .unwrap()
                .starts_with(&prefix.replace("/Im", resource))
        );
        let updated = open_display(&saved);
        assert_eq!(
            render(&*page, 20, 49, 440, 158).pixels,
            render(&*updated, 20, 49, 440, 158).pixels
        );
        assert_ne!(
            render(&*page, 20, 229, 440, 158).pixels,
            render(&*updated, 20, 229, 440, 158).pixels
        );
    }

    // 2. Inline image data resembling operators is skipped when rewriting a later figure.
    let inline_pdf = sample(
        "",
        &format!(
            "q 128 0 0 32 20 270 cm BI /W 32 /H 4 /CS /G /BPC 8 ID {} EI Q\n\
             q 440 0 0 160 20 12 cm /Im Do Q",
            "/Im Do--".repeat(16)
        ),
        false,
    );
    let page = open_display(&inline_pdf);
    let edit = enhancement_at(&*page, 70., 290., Strength::Standard);
    assert_eq!(edit.image.ordinal, 1);
    let saved = apply_page0(&inline_pdf, vec![edit]);
    validate(&saved, 2, None).unwrap();
    let copy = MupdfEngine.open_bytes(&saved).unwrap();
    let updated = copy.display(0).unwrap();
    assert_eq!(
        render(&*page, 20, 98, 128, 32).pixels,
        render(&*updated, 20, 98, 128, 32).pixels
    );
    assert_ne!(
        render(&*page, 20, 228, 440, 160).pixels,
        render(&*updated, 20, 228, 440, 160).pixels
    );
    assert_eq!(
        render(&*page, 20, 228, 440, 160).pixels,
        render(&*copy.display(1).unwrap(), 20, 228, 440, 160).pixels
    );

    // 3. Idle cache drops unreferenced variants and rebuilds identical pixels.
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("photo.pdf");
    std::fs::write(&source, sample("", CONTENT, false)).unwrap();
    let doc = MupdfEngine.open(&source).unwrap();
    let page = doc.display(0).unwrap();
    let edits = [enhancement_at(&*page, 100., 128., Strength::Standard)];
    let variant = page.sharpened(&edits).unwrap();
    let before = render(&*variant, 20, 48, 440, 160);
    let weak = Arc::downgrade(&variant);
    assert!(cached_bytes() > 0);
    release_idle(usize::MAX);
    assert!(Arc::ptr_eq(&variant, &page.sharpened(&edits).unwrap()));
    drop(variant);
    release_idle(usize::MAX);
    assert!(weak.upgrade().is_none());
    assert_eq!(
        render(&*page.sharpened(&edits).unwrap(), 20, 48, 440, 160).pixels,
        before.pixels
    );
    assert!(!doc.has_changes());
}

#[test]
fn sharpen_view_and_save_only_one_use_of_shared_image_and_shared_form() {
    for content in [CONTENT.to_owned(), CONTENT.replace("/Im", "/Fm")] {
        let bytes = sample("", &content, false);
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Original.pdf");
        std::fs::write(&source, &bytes).unwrap();
        let doc = MupdfEngine.open(&source).unwrap();
        let page = doc.display(0).unwrap();
        let original = render(&*page, 20, 48, 440, 160);
        let image = page.image_at(Point::new(100., 128.)).unwrap();
        let edits = vec![normal(image)];
        let enhanced = page.sharpened(&edits).unwrap();
        let after = render(&*enhanced, 20, 48, 440, 160);
        assert_eq!(
            render(&*enhanced, 20, 228, 440, 160).pixels,
            original.pixels
        );
        assert_eq!(render(&*page, 20, 48, 440, 160).pixels, original.pixels);
        assert!(!doc.has_changes());
        assert!(energy(&after.pixels, 4) > energy(&original.pixels, 4) * 12 / 10);
        let target = dir.path().join("Copy.pdf");
        write_enhanced_copy(&source, &target, BTreeMap::from([(0, edits)]));
        let saved = MupdfEngine.open(&target).unwrap();
        assert_eq!(saved.page_count().unwrap(), 2);
        let first = saved.display(0).unwrap();
        assert_eq!(render(&*first, 20, 48, 440, 160).pixels, after.pixels);
        assert_eq!(render(&*first, 20, 228, 440, 160).pixels, original.pixels);
        assert_eq!(
            render(&*saved.display(1).unwrap(), 20, 48, 440, 160).pixels,
            original.pixels
        );
        assert_eq!(first.search("Chemistry").unwrap().len(), 1);
        assert_eq!(saved.annotations(0).unwrap()[0].contents, "Grade A");
        assert_eq!(saved.fields(0).unwrap()[0].value, "Student");
        assert_eq!(saved.outline().unwrap()[0].title, "Reactions");
        let links = saved.links(0).unwrap();
        assert_eq!(links, doc.links(0).unwrap());
        assert!(matches!(
            links.as_slice(),
            [crate::engine::Link {
                target: crate::engine::LinkTarget::Page { index: 1, .. },
                ..
            }]
        ));
        assert_eq!(std::fs::read(source).unwrap(), bytes);
        assert!(validate(&bytes, 3, None).is_err());
        assert!(validate(b"bad copy", 2, None).is_err());
    }
}

/// The screen's stream is packed in a hurry. A file keeps the same pixels in
/// clearly fewer bytes, those of the mask included.
#[test]
fn sharpen_saves_the_same_pixels_in_a_smaller_stream() {
    let samples = image::RgbImage::from_raw(440, 160, diagram()).unwrap();
    let mask = image::imageops::grayscale(&samples);
    let rows = |bytes: &[u8], width: usize| -> Vec<u8> {
        (bytes.chunks_exact(width))
            .flat_map(|row| [&[0], row].concat())
            .collect()
    };
    let quick = |bytes: &[u8], width| mupdf::Image::deflate(&rows(bytes, width)).unwrap();
    let mask = mupdf::Image::packed(440, 160, 1, &quick(&mask, 440), None).unwrap();
    let color = quick(&samples, 440 * 3);
    let shown = mupdf::Image::packed(440, 160, 3, &color, Some(&mask)).unwrap();
    let saved = shown.repacked().unwrap();
    let pixels = |image: &mupdf::Image| image.to_pixmap().unwrap().samples().to_vec();
    assert_eq!(pixels(&saved), pixels(&shown));
    let (before, after) = (shown.mask().unwrap(), saved.mask().unwrap());
    assert_eq!(pixels(&after), pixels(&before));
    for (small, large) in [(&saved, &shown), (&after, &before)] {
        let (small, large) = (small.packed_len(), large.packed_len());
        assert!(small * 12 < large * 11, "{large} -> {small}");
    }
}

#[test]
fn sharpen_color_key_and_soft_mask_stay_transparent_in_view_and_encrypted_copy() {
    let keyed = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /XObject << /Im 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        stream("/Type /XObject /Subtype /Image /Width 8 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Mask [0 0]", &[0, 0, 0, 0, 220, 140, 70, 240]),
        stream("", b"1 0 0 rg 0 0 200 100 re f q 200 0 0 100 0 0 cm /Im Do Q"),
    ]);
    let masked = sample(
        "/CropBox [20 100 220 200]",
        "1 0 0 rg 20 100 200 100 re f q 200 0 0 100 20 100 cm /Im Do Q",
        true,
    );
    for (bytes, n) in [(keyed, 1), (masked, 2)] {
        let original = MupdfEngine.open_bytes(&bytes).unwrap();
        let page = original.display(0).unwrap();
        assert_eq!(hit(&*page, 15., 50.), Some(0));
        let image = page.image_at(Point::new(180., 50.)).unwrap();
        let edits = vec![normal(image)];
        let screen = render(&*page.sharpened(&edits).unwrap(), 0, 0, 200, 100);
        assert_eq!(&screen.pixels[..3], &[255, 0, 0]);
        let out = apply(&bytes, &Enhancements::from([(0, edits)]), Some("practice")).unwrap();
        assert!(validate(&out, n, None).is_err());
        let copy = validate(&out, n, Some("practice")).unwrap();
        let saved = render(&*copy.display(0).unwrap(), 0, 0, 200, 100);
        assert_eq!(&saved.pixels[..3], &[255, 0, 0]);
        assert!(
            saved.pixels == screen.pixels,
            "mask or color shifted in {n}-page copy"
        );
    }
}

#[test]
fn sharpen_sampling_rotation_stale_target_and_clipped_patterns() {
    // 1. Interpolated image keeps exact sampling parity.
    let interp = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 40] /Resources << /XObject << /Im 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        stream("/Type /XObject /Subtype /Image /Width 8 /Height 1 /Interpolate true /ColorSpace /DeviceGray /BitsPerComponent 8", &[240, 180, 100, 60, 80, 170, 210, 240]),
        stream("", b"q 160 0 0 40 0 0 cm /Im Do Q"),
    ]);
    let page = MupdfEngine.open_bytes(&interp).unwrap().display(0).unwrap();
    let edits = vec![enhancement_at(&*page, 20., 10., Strength::Standard)];
    let screen = render(&*page.sharpened(&edits).unwrap(), 0, 0, 160, 40);
    let saved = validate(
        &apply(&interp, &Enhancements::from([(0, edits)]), None).unwrap(),
        1,
        None,
    )
    .unwrap();
    assert!(render(&*saved.display(0).unwrap(), 0, 0, 160, 40).pixels == screen.pixels);

    // 2. Rotated cropped placement matches at native resolution and rejects stale ordinals.
    let source = sample(
        "/CropBox [10 50 450 330] /Rotate 90",
        "q 120 0 0 60 40 200 cm /Im Do Q",
        false,
    );
    let page = MupdfEngine.open_bytes(&source).unwrap().display(0).unwrap();
    let edits = vec![enhancement_at(&*page, 180., 60., Strength::Strong)];
    let expected = render(&*page.sharpened(&edits).unwrap(), 150, 30, 60, 120);
    let mut changes = Enhancements::from([(0, edits)]);
    let saved = validate(&apply(&source, &changes, None).unwrap(), 2, None).unwrap();
    let actual = render(&*saved.display(0).unwrap(), 150, 30, 60, 120);
    let before = render(&*page, 150, 30, 60, 120);
    let dist = |a: &Bitmap, b: &Bitmap| -> u64 {
        a.pixels
            .iter()
            .zip(&b.pixels)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum()
    };
    assert!(dist(&actual, &expected) < dist(&actual, &before));
    let native = |p: &dyn PageDisplay| {
        p.render(
            4.,
            PixelRect {
                x: 600,
                y: 120,
                width: 240,
                height: 480,
            },
        )
        .unwrap()
        .pixels
    };
    let view = page.sharpened(&changes[&0]).unwrap();
    assert!(native(&*view) == native(&*saved.display(0).unwrap()));
    changes.get_mut(&0).unwrap()[0].image.ordinal += 1;
    assert!(apply(&source, &changes, None).is_err());

    // 3. Clipped pattern sharing an image never shifts direct figure ordinals or icon pixels.
    let data: Vec<u8> = (0..64 * 18)
        .map(|i| [246, 241, 183, 74, 119, 211, 246, 246][i % 8])
        .collect();
    let pat = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 160] /Resources << /Pattern << /Pt 6 0 R >> /XObject << /Im 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", b"q /Pattern cs /Pt scn 11 137 14 12 re f Q q 128 0 0 36 16 89 cm /Im Do Q q /Pattern cs /Pt scn 50 70 12 10 re f Q q 128 0 0 36 16 17 cm /Im Do Q"),
        stream("/Type /XObject /Subtype /Image /Width 64 /Height 18 /ColorSpace /DeviceGray /BitsPerComponent 8", &data),
        stream("/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 160 160] /XStep 160 /YStep 160 /Resources << /XObject << /Im 5 0 R >> >>", b"q 160 0 0 160 0 0 cm /Im Do Q"),
    ]);
    let page = MupdfEngine.open_bytes(&pat).unwrap().display(0).unwrap();
    let edit = enhancement_at(&*page, 74., 53., Strength::Strong);
    let changes = BTreeMap::from([(0, vec![edit])]);
    let expected = page.sharpened(&changes[&0]).unwrap();
    let actual = validate(&apply(&pat, &changes, None).unwrap(), 1, None)
        .unwrap()
        .display(0)
        .unwrap();
    let crop = |p: &dyn PageDisplay, y, h| render(p, 0, y, 160, h).pixels;
    assert!(crop(&*page, 0, 32).iter().any(|&x| x < 140));
    assert!(crop(&*page, 35, 36) != crop(&*actual, 35, 36));
    assert!(crop(&*page, 0, 32) == crop(&*actual, 0, 32));
    assert!(crop(&*page, 76, 84) == crop(&*actual, 76, 84));
    assert!(crop(&*expected, 0, 160) == crop(&*actual, 0, 160));
    assert_eq!(
        (
            hit(&*page, 17., 18.),
            edit.image.ordinal,
            hit(&*page, 74., 123.)
        ),
        (None, 0, Some(1))
    );
}

/// Generated masked figures match 1:1 between live preview and reopened copy at 1×, 2×, and 4×.
#[test]
fn sharpen_render_selected_figures() {
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("Lines.pdf");
    let before = masked_lines();
    fs::write(&input, &before).unwrap();
    let pdf = mupdf::pdf::PdfDocument::from_bytes(&before).unwrap();
    let doc = MupdfEngine.open(&input).unwrap();
    let count = doc.page_count().unwrap();
    let scale_at = |zoom| crate::engine::zoom_to_scale(zoom) * 2.;
    let full = |page: &dyn PageDisplay, scale: f32| PixelRect {
        x: 0,
        y: 0,
        width: (page.size().width * scale).ceil() as u32,
        height: (page.size().height * scale).ceil() as u32,
    };
    let mut figures = Enhancements::new();
    for n in 0..count {
        let list = pdf
            .load_pdf_page(n as i32)
            .unwrap()
            .to_display_list(false)
            .unwrap();
        let page = doc.display(n).unwrap();
        for image in replay::images(&list)
            .unwrap()
            .pictures
            .into_iter()
            .filter(|i| i.size.0 >= 100)
        {
            let [a, b, c, d, e, f] = image.transform;
            assert!(
                (1..20)
                    .flat_map(|y| (1..20).map(move |x| (x as f32 / 20., y as f32 / 20.)))
                    .map(|(u, v)| Point::new(a * u + c * v + e, b * u + d * v + f))
                    .any(|p| page.image_at(p) == Some(image)),
                "no visible right-click target in figure"
            );
            figures.entry(n).or_default().push(normal(image));
        }
    }
    assert!(!figures.is_empty());
    for (level, name) in [(Strength::Standard, "crisp"), (Strength::Strong, "strong")] {
        let mut live = BTreeMap::new();
        for (&n, edits) in &mut figures {
            for edit in edits.iter_mut() {
                edit.settings = with(level);
            }
            live.insert(n, doc.display(n).unwrap().sharpened(edits).unwrap());
        }
        let target = temp.path().join(format!("{name}.pdf"));
        write_enhanced_copy(&input, &target, figures.clone());
        let copy = MupdfEngine.open(&target).unwrap();
        assert_eq!(copy.page_count().unwrap(), count);
        assert_eq!(copy.outline().unwrap(), doc.outline().unwrap());
        for (n, variant) in live {
            let saved = copy.display(n).unwrap();
            for zoom in [1., 2., 4.] {
                let scale = scale_at(zoom);
                let mut area = full(&*saved, scale);
                if zoom != 2. {
                    area.x = area.width as i32 / 7;
                    area.y = area.height as i32 / 12;
                    area.width = area.width.min(1420).min(area.width - area.x as u32);
                    area.height = area.height.min(1080).min(area.height - area.y as u32);
                }
                assert_eq!(
                    variant.render(scale, area).unwrap(),
                    saved.render(scale, area).unwrap()
                );
            }
        }
    }
    assert!(!doc.has_changes());
    assert_eq!(fs::read(input).unwrap(), before);
}

#[test]
fn sharpen_type3_forms_soft_masks_and_figure_copy() {
    // 1. Type 3 vector font drops unused original picture data; image-referencing font keeps it.
    let outline_pdf = type3_over_figure(OUTLINE_H, true);
    let page = open_display(&outline_pdf);
    let edit = enhancement_at(&*page, 21., 61., Strength::Standard);
    let saved = apply_page0(&outline_pdf, vec![edit]);
    let xobjs = mupdf::pdf::PdfDocument::from_bytes(&saved)
        .unwrap()
        .load_pdf_page(0)
        .unwrap()
        .resources()
        .unwrap()
        .get_dict("XObject")
        .unwrap()
        .unwrap();
    assert_eq!(xobjs.dict_len().unwrap(), 1);

    let glyph_img_pdf = type3_over_figure(b"700 0 d0 q 600 0 0 800 0 0 cm /Im1 Do Q", true);
    let page = open_display(&glyph_img_pdf);
    let edit = enhancement_at(&*page, 21., 61., Strength::Strong);
    let reopened = open_display(&apply_page0(&glyph_img_pdf, vec![edit]));
    let glyphs = render(&*page, 0, 0, 80, 35).pixels;
    assert!(glyphs.iter().filter(|&&v| v < 200).count() > 80);
    assert_eq!(glyphs, render(&*reopened, 0, 0, 80, 35).pixels);
    assert_ne!(
        render(&*page, 0, 42, 80, 38),
        render(&*reopened, 0, 42, 80, 38)
    );

    // 2. Two forms inheriting page XObject separate cleanly.
    let forms = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 80] /Resources << /XObject << /Art 4 0 R /Photo 6 0 R >> >> /Contents 5 0 R >>".to_vec(),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 1 1]", b"/Photo Do"),
        stream("", b"q 48 0 0 20 10 50 cm /Art Do Q q 48 0 0 20 10 10 cm /Art Do Q"),
        stream("/Type /XObject /Subtype /Image /Width 32 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8", &[255, 210, 83, 230].repeat(128)),
    ]);
    let page = open_display(&forms);
    let edit = enhancement_at(&*page, 21., 61., Strength::Strong);
    assert_eq!(edit.image.ordinal, 1);
    let reopened = open_display(&apply_page0(&forms, vec![edit]));
    let live = page.sharpened(&[edit]).unwrap();
    assert_eq!(
        render(&*page, 0, 0, 80, 40).pixels,
        render(&*reopened, 0, 0, 80, 40).pixels
    );
    assert_ne!(
        render(&*page, 0, 40, 80, 40).pixels,
        render(&*reopened, 0, 40, 80, 40).pixels
    );
    assert_eq!(
        render(&*live, 0, 40, 80, 40).pixels,
        render(&*reopened, 0, 40, 80, 40).pixels
    );

    // 3. Detached copy keeps uncached Type 3 text above the figure.
    let detached_src = type3_over_figure(OUTLINE_H, false);
    let source = open_display(&detached_src);
    let edits = vec![enhancement_at(&*source, 21., 61., Strength::Standard)];
    let shown = source.sharpened(&edits).unwrap();
    let detached = open_display(&apply_page0(&detached_src, edits));
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 240,
        height: 240,
    };
    let (actual, expected) = (
        detached.render(3., area).unwrap(),
        shown.render(3., area).unwrap(),
    );
    let ink = |p: &Bitmap| {
        p.pixels[..240 * 100 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|c| c[0] < 40)
            .count()
    };
    assert!(ink(&expected) > 500 && ink(&actual) == ink(&expected) && actual == expected);

    // 4. Soft-mask detail restoration preserves the second use and upgrades only the targeted image.
    let masked = masked_lines();
    let page = MupdfEngine.open_bytes(&masked).unwrap().display(0).unwrap();
    let image = page.image_at(Point::new(17.75, 25.)).unwrap();
    let frame = |p: &dyn PageDisplay, y| {
        p.render(
            4.,
            PixelRect {
                x: 8,
                y,
                width: 384,
                height: 192,
            },
        )
        .unwrap()
    };
    let (original, other) = (frame(&*page, 16), frame(&*page, 240));
    let mut previous = original.clone();
    for strength in [Strength::Standard, Strength::Strong] {
        let edits = vec![Enhancement {
            image,
            settings: with(strength),
        }];
        let shown = frame(&*page.sharpened(&edits).unwrap(), 16);
        assert_ne!(shown, previous);
        let dark = |x: usize, y: usize| 255 - shown.pixels[(384 * y + x) * 4 + 2];
        for y in 38..150 {
            for x in [20, 24, 44] {
                assert!((3 * x..3 * x + 6).map(|x| dark(x, y)).max().unwrap() > 130);
            }
            assert!(dark(69, y) < 6);
        }
        for y in [18, 24] {
            for x in [62, 68] {
                assert!(dark(x * 3 + 2, y * 3 + 2) > 100);
            }
        }
        assert_eq!(frame(&*page.sharpened(&edits).unwrap(), 240), other);
        assert_eq!(
            &shown.pixels[(384 * 98 + 244) * 4..][..4],
            &[255, 0, 0, 255]
        );
        let out = apply(&masked, &Enhancements::from([(0, edits)]), None).unwrap();
        let saved = validate(&out, 1, None).unwrap().display(0).unwrap();
        assert_eq!(
            (frame(&*saved, 16), frame(&*saved, 240), frame(&*page, 16)),
            (shown.clone(), other.clone(), original.clone())
        );
        let list = mupdf::pdf::PdfDocument::from_bytes(&out)
            .unwrap()
            .load_pdf_page(0)
            .unwrap()
            .to_display_list(false)
            .unwrap();
        let ids = replay::images(&list).unwrap().pictures;
        assert!(ids[0].size.0 >= 384 && ids[0].size.1 >= 192 && ids[1].size == (128, 64));
        previous = shown;
    }

    // 5. Figure copy preserves transparency mask and native aspect ratio.
    let page = MupdfEngine
        .open_bytes(&sample("", CONTENT, true))
        .unwrap()
        .display(0)
        .unwrap();
    let image = page.image_at(Point::new(350., 128.)).unwrap();
    let plain = page.figure_pixels(image, &[]).unwrap();
    assert_eq!((plain.width, plain.height), (440, 160));
    let changed = page.figure_pixels(image, &[normal(image)]).unwrap();
    for pixels in [plain, changed] {
        assert_eq!(pixels.pixels[3], 0);
        assert_eq!(pixels.pixels[pixels.pixels.len() - 1], 255);
        assert_eq!(pixels.width * 160, pixels.height * 440);
    }
}

#[test]
fn property_p7_sharpen_and_trim_preserve_shared_objects() {
    use crate::annotation::Kind;
    let mut rng = crate::random::Rng::new(0xc06e_0007);
    for round in 0..2 {
        let content = if round % 2 == 0 {
            CONTENT.to_owned()
        } else {
            CONTENT.replace("/Im", "/Fm")
        };
        let bytes = sample_with_ink("", &content, round == 1, true);
        let mut doc = MupdfEngine.open_bytes(&bytes).unwrap();
        let index = rng.usize(2);
        let mut mark = doc
            .annotations(0)
            .unwrap()
            .into_iter()
            .filter(|a| matches!(a.kind, Kind::Ink(_)))
            .nth(index)
            .unwrap();
        let end = 25. + rng.usize(50) as f32;
        mark.kind = Kind::Ink(vec![vec![
            Point::new(12., 388.),
            Point::new(end, 400. - end),
        ]]);
        doc.update_annotation(0, &mark, None).unwrap();
        let saved = doc.save().unwrap();
        let pdf = mupdf::pdf::PdfDocument::from_bytes(&saved).unwrap();
        let appearance = |id| {
            pdf.new_indirect(id, 0)
                .unwrap()
                .get_dict("AP")
                .unwrap()
                .unwrap()
                .get_dict("N")
                .unwrap()
                .unwrap()
        };
        assert_ne!(
            appearance(15).as_indirect().unwrap(),
            appearance(16).as_indirect().unwrap()
        );
        assert_eq!(
            appearance(16 - index as i32).read_stream().unwrap(),
            b"12 12 m 88 88 l S\n"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.pdf");
        std::fs::write(&path, &saved).unwrap();
        let original = MupdfEngine.open(&path).unwrap();
        let page = original.display(0).unwrap();
        let (y, other) = if rng.usize(2) == 0 {
            (48, 228)
        } else {
            (228, 48)
        };
        let image = page.image_at(Point::new(350., y as f32 + 80.)).unwrap();
        let edits = vec![normal(image)];
        let preview = page.sharpened(&edits).unwrap();
        let pixels = |page: &dyn PageDisplay, y| render(page, 20, y, 440, 160).pixels;
        assert_ne!(pixels(&*preview, y), pixels(&*page, y));
        assert_eq!(pixels(&*preview, other), pixels(&*page, other));
        let copy = dir.path().join("export.pdf");
        write_enhanced_copy(&path, &copy, BTreeMap::from([(0, edits)]));
        let reopened = MupdfEngine.open(&copy).unwrap();
        let edited = reopened.display(0).unwrap();
        assert_eq!(pixels(&*edited, other), pixels(&*page, other));
        assert_eq!(pixels(&*edited, y), pixels(&*preview, y));
        assert_eq!(edited.search("Chemistry").unwrap().len(), 1);
        assert_eq!(std::fs::read(path).unwrap(), saved);
    }
}

#[test]
fn figure_layer_survives_save_new_grade_export_print_and_inverse() {
    use crate::worker::{DocumentHandle, Edit, FileStamp, GuardedWriter};
    use futures::executor::block_on;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Sample.pdf");
    let bytes = sample("", CONTENT, false);
    std::fs::write(&source, &bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), source.clone());
    block_on(opened).unwrap().unwrap();
    let page = block_on(handle.display(0)).unwrap().unwrap();
    let image = page.image_at(Point::new(100., 128.)).unwrap();
    let edits = vec![normal(image)];
    let after = page.sharpened(&edits).unwrap();
    let expected = render(&*after, 20, 48, 440, 160);
    let original = render(&*page, 20, 48, 440, 160);
    assert_ne!(expected, original);
    let map = BTreeMap::from([(0, edits)]);
    let writer = || -> GuardedWriter {
        let path = source.clone();
        Box::new(move |data, stamp| {
            assert_eq!(FileStamp::of_path(&path).ok().as_ref(), stamp);
            std::fs::write(&path, data).unwrap();
            Ok(Some(FileStamp::of_path(&path).unwrap()))
        })
    };
    // Keep the worker inside an earlier export until Save and Undo are
    // both queued. The stale Save may not briefly publish a filtered file.
    let (release, wait) = std::sync::mpsc::channel();
    let export = handle.export(
        Default::default(),
        Box::new(move |_| {
            wait.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            Ok(())
        }),
    );
    handle.set_figures(map.clone());
    let save = handle.save_guarded(Box::new(|_, _| panic!("superseded save wrote")));
    handle.set_figures(Default::default());
    release.send(()).unwrap();
    block_on(export).unwrap().unwrap();
    block_on(save).unwrap().unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    handle.set_figures(map.clone());
    block_on(handle.save_markup(Box::new(|_, _| panic!("background image write")), None))
        .unwrap()
        .unwrap();
    handle.set_figures(Default::default());
    block_on(handle.save_guarded(Box::new(|_, _| panic!("clean close wrote"))))
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    handle.set_figures(map.clone());
    for selected in [None, Some(vec![0])] {
        let export = dir.path().join("copy.pdf");
        let path = export.clone();
        block_on(handle.export(
            crate::engine::ExportOptions {
                pages: selected,
                ..Default::default()
            },
            Box::new(move |data| std::fs::write(path, data).map_err(|e| e.to_string())),
        ))
        .unwrap()
        .unwrap();
        let copy = MupdfEngine.open(&export).unwrap();
        assert_eq!(
            render(&*copy.display(0).unwrap(), 20, 48, 440, 160),
            expected
        );
    }
    let print = block_on(handle.print_copy()).unwrap().unwrap();
    assert_eq!(render(&*open_display(&print), 20, 48, 440, 160), expected);
    block_on(handle.save_guarded(writer())).unwrap().unwrap();
    assert!(!handle.figures_dirty(&map));
    let saved = MupdfEngine.open(&source).unwrap();
    assert_eq!(
        render(&*saved.display(0).unwrap(), 20, 48, 440, 160),
        expected
    );
    assert_eq!(
        render(&*saved.display(0).unwrap(), 20, 228, 440, 160),
        original
    );
    assert_eq!(
        render(&*saved.display(1).unwrap(), 20, 48, 440, 160),
        original
    );
    assert_eq!(saved.outline().unwrap()[0].title, "Reactions");
    assert_eq!(saved.links(0).unwrap().len(), 1);
    assert_eq!(saved.fields(0).unwrap()[0].value, "Student");
    assert_eq!(saved.annotations(0).unwrap()[0].contents, "Grade A");
    assert_eq!(
        saved.display(0).unwrap().search("Chemistry").unwrap().len(),
        1
    );
    block_on(handle.edit(
        0,
        Edit::SetField {
            id: 11,
            value: "Grade B+".into(),
        },
    ))
    .unwrap()
    .unwrap();
    handle.set_figures(Default::default());
    block_on(handle.save_markup(writer(), None))
        .unwrap()
        .unwrap();
    assert!(handle.figures_dirty(&Default::default()));
    let graded = MupdfEngine.open(&source).unwrap();
    assert_eq!(
        render(&*graded.display(0).unwrap(), 20, 48, 440, 160),
        expected
    );
    assert_eq!(graded.fields(0).unwrap()[0].value, "Grade B+");
    block_on(handle.save_guarded(writer())).unwrap().unwrap();
    let restored = MupdfEngine.open(&source).unwrap();
    assert_eq!(
        render(&*restored.display(0).unwrap(), 20, 48, 440, 160),
        original
    );
    assert_eq!(restored.fields(0).unwrap()[0].value, "Grade B+");
    assert_eq!(restored.annotations(0).unwrap()[0].contents, "Grade A");
}

mod copy;
mod coverage;
mod superseded;
