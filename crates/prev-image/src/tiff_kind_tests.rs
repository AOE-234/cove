use super::*;
use crate::ImageFormat::Tiff;
use crate::decode::{CopyOnly, copy_only, decode};

const SHORT: u16 = 3;
const LONG: u16 = 4;

/// A TIFF of these tags. The places of `data` go into tag `offsets`.
fn tiff(tags: &[(u16, u16, &[u32])], offsets: u16, data: &[Vec<u8>]) -> Vec<u8> {
    let sizes: Vec<u32> = data.iter().map(|part| part.len() as u32).collect();
    let head = 8 + 2 + 12 * (tags.len() + 2) + 4;
    let outside = |kind: u16, count: usize| {
        let length = count * if kind == SHORT { 2 } else { 4 };
        if length > 4 { length } else { 0 }
    };
    let lists: usize = tags.iter().map(|tag| outside(tag.1, tag.2.len())).sum();
    let mut at = (head + lists + 2 * outside(LONG, data.len())) as u32;
    let mut places = Vec::new();
    for size in &sizes {
        places.push(at);
        at += size;
    }
    let counts = if offsets == 273 { 279 } else { 325 };
    let mut tags = tags.to_vec();
    tags.push((offsets, LONG, &places));
    tags.push((counts, LONG, &sizes));
    tags.sort_by_key(|tag| tag.0);

    let mut out = b"II*\0\x08\0\0\0".to_vec();
    let mut lists = Vec::new();
    out.extend((tags.len() as u16).to_le_bytes());
    for (tag, kind, values) in tags {
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend((values.len() as u32).to_le_bytes());
        let mut value: Vec<u8> = Vec::new();
        for number in values {
            let bytes = number.to_le_bytes();
            value.extend(&bytes[..if kind == SHORT { 2 } else { 4 }]);
        }
        if value.len() > 4 {
            out.extend(((head + lists.len()) as u32).to_le_bytes());
            lists.extend(value);
        } else {
            value.resize(4, 0);
            out.extend(value);
        }
    }
    out.extend([0; 4]);
    out.extend(lists);
    data.iter().for_each(|part| out.extend(part));
    out
}

fn dots(file: &[u8]) -> Vec<[u8; 4]> {
    let frame = decode(file, Tiff).unwrap().frames.remove(0);
    frame.pixels.as_chunks::<4>().0.to_vec()
}

#[test]
fn a_palette_opens_and_its_table_is_not_kept() {
    let table: Vec<u32> = (0..768)
        .map(|n| match n {
            1 | 258 | 515 => 0xffff,
            _ => 0,
        })
        .collect();
    let file = tiff(
        &[
            (256, LONG, &[4]),
            (257, LONG, &[1]),
            (258, SHORT, &[8]),
            (259, SHORT, &[1]),
            (262, SHORT, &[3]),
            (277, SHORT, &[1]),
            (278, LONG, &[1]),
            (320, SHORT, &table),
        ],
        273,
        &[vec![1, 2, 3, 0]],
    );
    let colors = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [0, 0, 0, 255],
    ];
    assert_eq!(dots(&file), colors);
    let frame = decode(&file, Tiff).unwrap().frames.remove(0);
    let new = crate::encode::encode(&frame, crate::encode::SaveFormat::Tiff).unwrap();
    let saved = crate::encode::carry_metadata(&file, new);
    assert_eq!(dots(&saved), colors);
    let mut reader = Decoder::new(Cursor::new(&saved)).unwrap();
    assert!(reader.find_tag(Tag::ColorMap).unwrap().is_none());
}

/// Three dots with these channels, each written as the step from the last.
fn stepped(photometric: u32, extra: &[u32], dots: [&[u8]; 3]) -> Vec<u8> {
    use std::io::Write;
    let samples = dots[0].len();
    let row = dots.concat();
    let step = |n: usize| match n.checked_sub(samples) {
        Some(left) => row[n].wrapping_sub(row[left]),
        None => row[n],
    };
    let steps: Vec<u8> = (0..row.len()).map(step).collect();
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(&steps).unwrap();
    tiff(
        &[
            (256, LONG, &[3]),
            (257, LONG, &[1]),
            (258, SHORT, &vec![8; samples]),
            (259, SHORT, &[8]),
            (262, SHORT, &[photometric]),
            (277, SHORT, &[samples as u32]),
            (278, LONG, &[1]),
            (317, SHORT, &[2]),
            (338, SHORT, extra),
        ],
        273,
        &[packed.finish().unwrap()],
    )
}

#[test]
fn channels_beside_the_colors_do_not_shift_them() {
    let colors = [[10, 20, 30, 255], [15, 25, 35, 255], [115, 25, 36, 255]];
    let one = [&[10, 20, 30, 7][..], &[15, 25, 35, 0], &[115, 25, 36, 9]];
    assert_eq!(dots(&stepped(2, &[0], one)), colors);
    let two = [
        &[10, 20, 30, 7, 1][..],
        &[15, 25, 35, 0, 2],
        &[115, 25, 36, 9, 3],
    ];
    assert_eq!(dots(&stepped(2, &[0, 0], two)), colors);
    let clear = [
        &[10, 20, 30, 255, 1][..],
        &[15, 25, 35, 255, 2],
        &[115, 25, 36, 0, 3],
    ];
    let dots = dots(&stepped(2, &[2, 0], clear));
    assert_eq!(dots[..2], colors[..2]);
    assert_eq!(dots[2][3], 0);
}

#[test]
fn a_channel_without_a_name_does_not_wrap_around_in_tiles() {
    let tile = |left: usize| {
        let dot = |n: usize| [(left + n % 16) as u8, (n / 16) as u8, 9, 3];
        (0..256).flat_map(dot).collect::<Vec<u8>>()
    };
    let file = tiff(
        &[
            (256, LONG, &[20]),
            (257, LONG, &[16]),
            (258, SHORT, &[8; 4]),
            (259, SHORT, &[1]),
            (262, SHORT, &[2]),
            (277, SHORT, &[4]),
            (322, LONG, &[16]),
            (323, LONG, &[16]),
            (338, SHORT, &[0]),
        ],
        324,
        &[tile(0), tile(16)],
    );
    let expected: Vec<_> = (0..320)
        .map(|n| [(n % 20) as u8, (n / 20) as u8, 9, 255])
        .collect();
    assert_eq!(dots(&file), expected);
}

#[test]
fn a_gray_picture_opens_when_its_second_channel_is_transparency() {
    let gray = [&[100, 128][..], &[200, 255], &[0, 0]];
    let shown = [[100, 100, 100, 128], [200, 200, 200, 255], [0; 4]];
    assert_eq!(dots(&stepped(1, &[2], gray)), shown);
    assert!(decode(&stepped(1, &[0], gray), Tiff).is_err());
}

#[test]
fn color_planes_in_tiles_open() {
    let plane = |color: usize, tile: usize| {
        let (left, top) = (tile % 2 * 16, tile / 2 * 16);
        let dot = |n: usize| (color * 80 + left + n % 16 + 2 * (top + n / 16)) as u8;
        (0..256).map(dot).collect::<Vec<u8>>()
    };
    let tiles: Vec<_> = (0..12).map(|n| plane(n / 4, n % 4)).collect();
    let file = tiff(
        &[
            (256, LONG, &[20]),
            (257, LONG, &[20]),
            (258, SHORT, &[8, 8, 8]),
            (259, SHORT, &[1]),
            (262, SHORT, &[2]),
            (277, SHORT, &[3]),
            (284, SHORT, &[2]),
            (322, LONG, &[16]),
            (323, LONG, &[16]),
        ],
        324,
        &tiles,
    );
    let expected: Vec<_> = (0..400)
        .map(|n| {
            let dot = (n % 20 + 2 * (n / 20)) as u8;
            [dot, dot + 80, dot + 160, 255]
        })
        .collect();
    assert_eq!(dots(&file), expected);
}

/// The Mac's reader shows such a file without its transparency.
#[test]
fn transparency_kept_in_a_plane_of_its_own_is_never_written_over() {
    let said = |colors: u32, planar: u32, tiles: bool, extra: &[u32]| {
        let samples = colors + extra.len() as u32;
        let (offsets, size) = if tiles { (324, 323) } else { (273, 278) };
        let bits = vec![8; samples as usize];
        let (light, planar, samples) = ([colors.min(2)], [planar], [samples]);
        let mut tags: Vec<(u16, u16, &[u32])> = vec![
            (256, LONG, &[16]),
            (257, LONG, &[16]),
            (258, SHORT, &bits),
            (259, SHORT, &[1]),
            (262, SHORT, &light),
            (277, SHORT, &samples),
            (size, LONG, &[16]),
            (284, SHORT, &planar),
        ];
        if tiles {
            tags.push((322, LONG, &[16]));
        }
        if !extra.is_empty() {
            tags.push((338, SHORT, extra));
        }
        let parts = if planar == [2] {
            samples[0] as usize
        } else {
            1
        };
        let part = vec![90; 256 * samples[0] as usize / parts];
        let file = tiff(&tags, offsets, &vec![part; parts]);
        assert!(decode(&file, Tiff).is_ok(), "{colors} {tiles} {extra:?}");
        copy_only(&file, Tiff)
    };
    for clear in [&[1][..], &[2]] {
        for (colors, tiles) in [(3, true), (1, true), (1, false)] {
            assert_eq!(said(colors, 2, tiles, clear), Some(CopyOnly::Notes));
        }
        assert_eq!(said(3, 1, true, clear), None);
        assert_eq!(said(3, 1, false, clear), None);
    }
    assert_eq!(said(3, 2, true, &[]), None);
    assert_eq!(said(3, 1, false, &[]), None);
}

/// Eight rows of three white dots and five black ones, as a fax.
#[test]
fn faxes_open_whatever_their_bit_order_and_strip_height() {
    let bits = format!("00110000011{}000000000001000000000001", "11".repeat(7));
    let packed: Vec<u8> = bits
        .as_bytes()
        .chunks(8)
        .map(|byte| {
            let text = std::str::from_utf8(byte).unwrap();
            u8::from_str_radix(&format!("{text:0<8}"), 2).unwrap()
        })
        .collect();
    let turned: Vec<u8> = packed.iter().map(|byte| byte.reverse_bits()).collect();
    for (order, rows, data) in [(1, 8, &packed), (2, 8, &turned), (1, 70_000, &packed)] {
        let file = tiff(
            &[
                (256, LONG, &[8]),
                (257, LONG, &[8]),
                (258, SHORT, &[1]),
                (259, SHORT, &[4]),
                (262, SHORT, &[0]),
                (266, SHORT, &[order]),
                (277, SHORT, &[1]),
                (278, LONG, &[rows]),
            ],
            273,
            std::slice::from_ref(data),
        );
        let row = [[255; 4], [255; 4], [255; 4]];
        let row: Vec<[u8; 4]> = row.into_iter().chain([[0, 0, 0, 255]; 5]).collect();
        assert_eq!(dots(&file), row.repeat(8), "order {order}, {rows} rows");
    }
}

#[test]
fn colors_multiplied_by_their_transparency_are_divided_again() {
    let one = |kind: u32| {
        tiff(
            &[
                (256, LONG, &[1]),
                (257, LONG, &[1]),
                (258, SHORT, &[8, 8, 8, 8]),
                (259, SHORT, &[1]),
                (262, SHORT, &[2]),
                (277, SHORT, &[4]),
                (278, LONG, &[1]),
                (338, SHORT, &[kind]),
            ],
            273,
            &[vec![128; 4]],
        )
    };
    assert_eq!(dots(&one(1)), [[255, 255, 255, 128]]);
    assert_eq!(dots(&one(2)), [[128; 4]]);
}
