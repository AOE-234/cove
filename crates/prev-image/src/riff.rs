//! Looking through the pieces of a WebP, without the readers' help.

/// The names and contents of the pieces after the file's own head.
pub(crate) fn pieces(file: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let inside = file.starts_with(b"RIFF").then(|| file.get(12..)).flatten();
    let mut rest = inside.unwrap_or_default();
    std::iter::from_fn(move || {
        let (name, more) = rest.split_at_checked(4)?;
        let (length, more) = more.split_first_chunk()?;
        let length = u32::from_le_bytes(*length) as usize;
        rest = more.get(length + length % 2..).unwrap_or_default();
        Some((name, more.get(..length).unwrap_or(more)))
    })
}

/// Pieces that hold others. The format knows none, and the reader of notes
/// goes one call deeper for each inside another.
pub(crate) fn has_lists(file: &[u8]) -> bool {
    pieces(file).any(|(name, _)| matches!(name, b"RIFF" | b"LIST" | b"seqt"))
}

/// Whether a moving WebP has a frame without transparency. The reader would
/// clear the wrong dots after one. A frame begins with sixteen bytes about it.
pub(crate) fn has_plain_frame(file: &[u8]) -> bool {
    pieces(file).any(|(name, frame)| name == b"ANMF" && frame.get(16..20) == Some(b"VP8 "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImageFormat;
    use crate::decode::{decode, tests::encode};
    use image::RgbaImage;

    fn piece(name: &[u8; 4], data: &[&[u8]]) -> Vec<u8> {
        let mut data = data.concat();
        let length = data.len() as u32;
        data.resize(data.len().next_multiple_of(2), 0);
        [&name[..], &length.to_le_bytes(), &data].concat()
    }

    #[test]
    fn a_moving_webp_clears_a_frame_that_says_so() {
        let frame = |left: [u8; 4], right: [u8; 4], flags: u8| {
            let image =
                RgbaImage::from_fn(4, 4, |x, _| image::Rgba(if x < 2 { left } else { right }));
            let still = encode(&image, image::ImageFormat::WebP);
            let header = [0, 0, 0, 0, 0, 0, 3, 0, 0, 3, 0, 0, 50, 0, 0, flags];
            piece(b"ANMF", &[&header, &still[12..]])
        };
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let pieces = [
            b"WEBP".to_vec(),
            piece(b"VP8X", &[&[0x12, 0, 0, 0, 3, 0, 0, 3, 0, 0]]),
            piece(b"ANIM", &[&[0; 6]]),
            frame(red, red, 1),
            frame([0; 4], blue, 0),
        ]
        .concat();
        let file = piece(b"RIFF", &[&pieces]);
        let decoded = decode(&file, ImageFormat::WebP).unwrap();
        assert!(decoded.frames[0].pixels[0] > 250);
        assert_eq!(decoded.frames[1].pixels[3], 0);
        assert!(decoded.frames[1].pixels[14] > 250);
        assert!(!has_plain_frame(&file));

        let plain = piece(b"ANMF", &[&[0; 16], &piece(b"VP8 ", &[&[0; 3]])]);
        let mixed = [&file[..], &plain].concat();
        assert!(has_plain_frame(&mixed));
        assert!(!has_plain_frame(b"RIFF"));
    }
}
