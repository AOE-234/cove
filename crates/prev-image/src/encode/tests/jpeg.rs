use super::*;

#[test]
fn jpeg_is_close_and_flattens_alpha() {
    let mut transparent = frame();
    transparent
        .pixels
        .iter_mut()
        .skip(3)
        .step_by(4)
        .for_each(|alpha| *alpha = 0);
    let bytes = encode(&transparent, SaveFormat::Jpeg { quality: 95 }).unwrap();
    let decoded = decode(&bytes, ImageFormat::Jpeg).unwrap();
    assert!(
        decoded.frames[0].pixels[..3]
            .iter()
            .all(|channel| *channel > 240),
        "transparent becomes white"
    );
}

#[test]
fn jpeg_preserves_opaque_neighbors_of_translucent_pixels() {
    let mut photo = frame();
    photo.pixels[..8].copy_from_slice(&[255, 0, 0, 128, 50, 60, 70, 255]);
    let format = SaveFormat::Jpeg { quality: 85 };
    let actual = encode_with_matte(&photo, format, [0, 0, 255]).unwrap();
    photo.pixels[..4].copy_from_slice(&[128, 0, 127, 255]);
    assert_eq!(actual, encode(&photo, format).unwrap());
}

#[test]
fn a_truncated_profile_does_not_block_saving() {
    let jpeg = original_jpeg();
    let damaged = [&jpeg[..2], b"\xff\xe2\x00\x0eICC_PROFILE\0", &jpeg[2..]].concat();
    let encoded = encode(&frame(), SaveFormat::Png).unwrap();
    let saved = carry_metadata(&damaged, encoded);
    assert!(crate::decode::decode(&saved, ImageFormat::Png).is_ok());
    assert!(crate::xmp::open(saved).unwrap().icc_profile().is_none());
}
