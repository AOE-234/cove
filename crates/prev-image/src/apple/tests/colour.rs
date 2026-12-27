use super::*;

fn close(pixels: &[u8], expected: [u8; 4]) -> bool {
    let near = |p: &[u8; 4]| p.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 3);
    pixels.as_chunks::<4>().0.iter().all(near)
}

#[test]
fn a_decoded_photo_has_the_colours_macos_gives_the_original() {
    let dir = folder("intent");
    let png = dir.0.join("wide.png");
    image::RgbImage::from_fn(64, 64, |x, y| {
        let i = y * 64 + x;
        image::Rgb([i % 16 * 17, i / 16 % 16 * 17, i / 256 * 17].map(|c| c as u8))
    })
    .save(&png)
    .unwrap();
    for name in ["ROMM RGB", "Display P3", "DCI(P3) RGB"] {
        let icc = format!("/System/Library/ColorSync/Profiles/{name}.icc");
        let args = ["--embedProfile".as_ref(), icc.as_ref(), png.as_os_str()];
        assert!(run("/usr/bin/sips", &args));
        let source = open(&Arc::new(std::fs::read(&png).unwrap())).unwrap();
        let original = primary(&source).unwrap();
        let decoded = draw(&original, Colours::Own).unwrap();
        let profile = DisplayProfile::from_image(&original).unwrap();
        for colours in [Colours::Srgb, Colours::Display] {
            let expected = draw(&original, colours).unwrap().pixels;
            let ours = profile.drawn(&decoded, colours).unwrap().pixels;
            let off = ours.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b));
            let worst = off.max().unwrap();
            assert!(worst <= 1, "{name}: {worst}");
        }
    }
}

#[test]
fn gray_and_cmyk_tiff_pages_become_rgb_pages() {
    use tiff::encoder::{TiffEncoder, colortype};
    let mut file = std::io::Cursor::new(Vec::new());
    let mut encoder = TiffEncoder::new(&mut file).unwrap();
    encoder
        .write_image::<colortype::Gray8>(8, 8, &[255; 64])
        .unwrap();
    encoder
        .write_image::<colortype::Gray8>(8, 8, &[0; 64])
        .unwrap();
    encoder
        .write_image::<colortype::CMYK8>(8, 8, &[0; 256])
        .unwrap();
    let mut pages = Vec::new();
    let count = tiff_pages(file.into_inner(), |page| {
        pages.push(page.pixels);
        Ok(())
    });
    assert_eq!(count, Ok(3));
    for (page, shade) in pages.iter().zip([255, 0, 255]) {
        assert!(close(page, [shade, shade, shade, 255]), "{:?}", &page[..4]);
    }
}

#[test]
fn a_gray_heic_opens_and_saves_again() {
    let dir = folder("gray");
    let [png, heic] = ["scan.png", "scan.heic"].map(|name| dir.0.join(name));
    image::GrayImage::from_fn(64, 32, |x, _| image::Luma([if x < 32 { 230 } else { 40 }]))
        .save(&png)
        .unwrap();
    let mut args: Vec<&std::ffi::OsStr> = ["-s", "format", "heic"].map(AsRef::as_ref).into();
    args.extend([png.as_os_str(), "--out".as_ref(), heic.as_os_str()]);
    assert!(run("/usr/bin/sips", &args));
    let original = std::fs::read(&heic).unwrap();
    let source = open(&Arc::new(original.clone())).unwrap();
    let image = primary(&source).unwrap();
    assert_ne!(
        unsafe { CGColorSpaceGetModel(CGImageGetColorSpace(image.0)) },
        CG_COLOR_SPACE_MODEL_RGB
    );
    let opened = crate::decode::decode(&original, ImageFormat::Heif).unwrap();
    let saved = encode_heic(&opened.frames[0], Some(original)).unwrap();
    let again = crate::decode::decode(&saved, ImageFormat::Heif).unwrap();
    assert_eq!((again.width(), again.height()), (64, 32));
    for row in again.frames[0].pixels.chunks(64 * 4) {
        assert!(close(&row[..24 * 4], [230, 230, 230, 255]));
        assert!(close(&row[40 * 4..], [40, 40, 40, 255]));
    }
}
