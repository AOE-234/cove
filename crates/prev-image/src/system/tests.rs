use super::*;
use crate::encode::{SaveFormat, carry_metadata, encode};

/// Smooth colour fields with a bright left edge, so a turn shows.
fn photo(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
        let red = if fx < 0.2 { 250.0 } else { 200.0 * (1.0 - fx) };
        image::Rgba([red as u8, (180.0 * fy) as u8, (160.0 * fx) as u8, 255])
    })
}

fn jpeg(photo: &RgbaImage, orientation: u16) -> Vec<u8> {
    use img_parts::ImageEXIF;
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode_image(&image::DynamicImage::ImageRgba8(photo.clone()).to_rgb8())
        .unwrap();
    let mut file = img_parts::jpeg::Jpeg::from_bytes(bytes.into()).unwrap();
    file.set_exif(Some(crate::exif_edit::fixture::exif(orientation).into()));
    file.encoder().bytes().to_vec()
}

/// The mean difference per channel, 0 to 255.
fn difference(a: &Frame, b: &Frame) -> f32 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let total: u64 = a
        .pixels
        .iter()
        .zip(&b.pixels)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    total as f32 / a.pixels.len() as f32
}

#[test]
fn mislabeled_and_broken_photos_are_refused() {
    let mut tiff = std::io::Cursor::new(Vec::new());
    photo(80, 40)
        .write_to(&mut tiff, image::ImageFormat::Tiff)
        .unwrap();
    for format in [ImageFormat::Raw, ImageFormat::Heif, ImageFormat::Avif] {
        assert!(crate::decode::decode(b"broken", format).is_err());
        assert!(crate::decode::decode(tiff.get_ref(), format).is_err());
    }
    for bytes in [Vec::new(), b"not a photo at all".to_vec()] {
        assert!(copy(&bytes, |_| 100).is_none());
    }
}

/// The rotation in the file is applied once, and the reduced copy matches.
#[test]
fn a_turned_heic_opens_upright() {
    let bytes = include_bytes!(
        "../../../prev-app/tests/common/place_tests/reading_bar_tests/ui_invariants/documents/west.heic"
    );
    let full = crate::decode::decode(bytes, ImageFormat::Heif)
        .unwrap()
        .frames
        .remove(0);
    assert_eq!((full.width, full.height), (96, 144));
    let small = copy(bytes, |_| 72).unwrap();
    assert_eq!((small.frame.width, small.frame.height), (48, 72));
    assert_eq!(small.size, (96, 144));
}

#[test]
fn turned_photos_come_out_the_same_way_up() {
    let photo = photo(800, 600);
    for orientation in [1, 3, 6, 8] {
        let file = jpeg(&photo, orientation);
        let ours = crate::decode::decode(&file, ImageFormat::Jpeg)
            .unwrap()
            .frames
            .remove(0);
        let whole = copy(&file, |(w, h)| w.max(h)).unwrap();
        assert_eq!(whole.size, (ours.width, ours.height));
        assert!(difference(&whole.frame, &ours) < 1.5, "{orientation}");
        let small = copy(&file, |_| 200).unwrap().frame;
        let ours = RgbaImage::from_raw(ours.width, ours.height, ours.pixels).unwrap();
        let ours = image::imageops::thumbnail(&ours, small.width, small.height);
        assert!(
            difference(&small, &super::whole(ours)) < 4.0,
            "{orientation}"
        );
    }
}

#[test]
fn a_saved_heic_keeps_its_colours_and_camera_notes() {
    let wide = ColorProfile::new_display_p3().encode().unwrap();
    let photo = whole(photo(640, 480));
    let exif = crate::exif_edit::fixture::exif(6);
    let xmp = br#"<x:xmpmeta><rdf:Description tiff:Orientation="6"/></x:xmpmeta>"#;
    let original = prev_heif::encode(
        (640, 480),
        &photo.pixels,
        96,
        Some(&wide),
        Some(&exif),
        Some(xmp),
    )
    .unwrap();
    let saved = encode_heic(&photo, Some(original)).unwrap();
    let opened = crate::decode::decode(&saved, ImageFormat::Heif).unwrap();
    assert!(difference(&opened.frames[0], &photo) < 1.5);
    assert_eq!(profile(&saved).as_deref(), Some(wide.as_slice()));
    assert!(opened.display_profile.is_some(), "Display P3 is wide");
    let (exif, xmp) = Picture::open(&saved).unwrap().notes();
    let notes = exif::Reader::new().read_raw(exif.unwrap()).unwrap();
    let field = |tag| notes.get_field(tag, exif::In::PRIMARY).unwrap();
    assert_eq!(
        field(exif::Tag::Orientation).value.get_uint(0),
        Some(1),
        "the turn is already in the pixels"
    );
    assert!(
        field(exif::Tag::Make)
            .display_value()
            .to_string()
            .contains("prevcam")
    );
    let xmp = String::from_utf8(xmp.unwrap()).unwrap();
    assert!(xmp.contains(r#"tiff:Orientation="1""#), "{xmp}");
    // The profile also follows the photo into other formats.
    let png = carry_metadata(&saved, encode(&photo, SaveFormat::Png).unwrap());
    let shown = crate::decode::decode(&png, ImageFormat::Png).unwrap();
    assert!(shown.display_profile.is_some());
}

/// It names its camera, but is not that camera's RAW.
#[test]
fn a_tiff_made_from_a_canon_photo_keeps_its_colours_and_notes() {
    use tiff::encoder::{TiffEncoder, colortype::RGB8};
    use tiff::tags::Tag;
    let wide = ColorProfile::new_adobe_rgb().encode().unwrap();
    let photo = whole(photo(80, 60));
    let mut original = std::io::Cursor::new(Vec::new());
    let mut writer = TiffEncoder::new(&mut original).unwrap();
    let mut page = writer.new_image::<RGB8>(80, 60).unwrap();
    let notes = page.encoder();
    notes.write_tag(Tag::Make, "Canon").unwrap();
    notes.write_tag(Tag::Model, "Canon EOS 80D").unwrap();
    notes.write_tag(Tag::IccProfile, wide.as_slice()).unwrap();
    page.write_data(&vec![90; 80 * 60 * 3]).unwrap();
    let saved = carry_metadata(
        original.get_ref(),
        encode(&photo, SaveFormat::Tiff).unwrap(),
    );
    assert_eq!(crate::tiff_meta::profile(&saved), Some(wide));
    let notes = exif::Reader::new().read_raw(saved).unwrap();
    let make = notes.get_field(exif::Tag::Make, exif::In::PRIMARY);
    assert_eq!(make.unwrap().display_value().to_string(), "\"Canon\"");
}

#[test]
fn wide_colours_become_srgb_numbers_and_plain_ones_stay() {
    let wide = ColorProfile::new_display_p3().encode().unwrap();
    let profile = DisplayProfile::from_icc(wide).unwrap();
    let grey_and_red = Frame {
        width: 2,
        height: 1,
        pixels: vec![128, 128, 128, 200, 234, 51, 35, 255],
        delay: Duration::ZERO,
    };
    let srgb = profile.to_srgb(&grey_and_red).unwrap().pixels;
    assert!(srgb[..3].iter().all(|n| n.abs_diff(128) <= 1), "{srgb:?}");
    assert_eq!(srgb[3], 200, "transparency stays");
    // Display P3 (234, 51, 35) is sRGB's full red.
    assert!(srgb[4] >= 253 && srgb[5] < 8 && srgb[6] < 8, "{srgb:?}");
    let plain = ColorProfile::new_srgb().encode().unwrap();
    assert!(DisplayProfile::from_icc(plain).is_none());
}

/// A large photo's colours are matched in bands on several cores, and must
/// come out as when they are matched at once.
#[test]
fn bands_match_colours_as_one_pass_does() {
    let profile =
        DisplayProfile::from_icc(ColorProfile::new_display_p3().encode().unwrap()).unwrap();
    let large = whole(photo(1301, 907));
    let mut once = vec![0; large.pixels.len()];
    let way = profile.way(Layout::Rgba, None).unwrap();
    way.transform(&large.pixels, &mut once).unwrap();
    assert!(profile.to_srgb(&large).unwrap().pixels == once);
}

#[test]
fn every_page_of_a_tiff_is_handed_over() {
    let mut file = std::io::Cursor::new(Vec::new());
    {
        use tiff::encoder::{TiffEncoder, colortype::RGB8};
        let mut writer = TiffEncoder::new(&mut file).unwrap();
        for (width, height, level) in [(30, 20, 40u8), (16, 40, 220)] {
            let page = vec![level; width as usize * height as usize * 3];
            writer.write_image::<RGB8>(width, height, &page).unwrap();
        }
    }
    let mut pages = Vec::new();
    let count = tiff_pages(file.into_inner(), |page| {
        pages.push((page.width, page.height, page.pixels[0]));
        Ok(())
    });
    assert_eq!(count, Ok(2));
    assert_eq!(pages, [(30, 20, 40), (16, 40, 220)]);
}
