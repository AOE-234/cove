use std::io::{Cursor, Write};

use exif::experimental::Writer;
use exif::{Context, Field, In, Tag, Value};
use image::RgbaImage;
use img_parts::jpeg::JpegSegment;

use super::*;
use crate::ImageFormat;
use crate::decode::{CopyOnly, Frame, copy_only, decode, tests::encode as picture};
use crate::encode::{SaveFormat, carry_metadata, encode};

const P3: &str = "/System/Library/ColorSync/Profiles/Display P3.icc";
const DATE: &str = "2024:05:06 07:08:09";

fn p3() -> Vec<u8> {
    std::fs::read(P3).unwrap()
}

fn block(profile: Option<Vec<u8>>) -> Vec<u8> {
    let text = |text: &str| Value::Ascii(vec![text.into()]);
    let mut fields = vec![
        (Tag::Make, text("Prevcam")),
        (Tag::Software, text("a name that does not fit in the entry")),
        (Tag::DateTime, text(DATE)),
        (Tag::DateTimeOriginal, text(DATE)),
    ];
    fields.extend(profile.map(|p| (Tag(Context::Tiff, 34675), Value::Undefined(p, 0))));
    let fields: Vec<Field> = fields
        .into_iter()
        .map(|(tag, value)| Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        })
        .collect();
    let mut writer = Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut out = Cursor::new(Vec::new());
    writer.write(&mut out, true).unwrap();
    out.into_inner()
}

/// The program's name now stands past the end of the file.
fn with_a_fault(mut tiff: Vec<u8>) -> Vec<u8> {
    let entry = [0x31, 0x01, 2, 0];
    let at = tiff.windows(4).position(|part| part == entry).unwrap();
    tiff[at + 8..at + 12].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
    tiff
}

fn small(format: image::ImageFormat) -> Vec<u8> {
    let photo = RgbaImage::from_fn(8, 6, |x, _| image::Rgba([200, 40 + x as u8 * 9, 30, 255]));
    if format == image::ImageFormat::Jpeg {
        let mut out = Cursor::new(Vec::new());
        let photo = image::DynamicImage::ImageRgba8(photo).to_rgb8();
        photo.write_to(&mut out, format).unwrap();
        return out.into_inner();
    }
    picture(&photo, format)
}

fn noted(format: image::ImageFormat, block: Vec<u8>) -> DynImage {
    let mut photo = crate::xmp::open(small(format)).unwrap();
    photo.set_icc_profile(Some(p3().into()));
    photo.set_exif(Some(block.into()));
    photo
}

fn png(change: impl FnOnce(&mut Vec<PngChunk>)) -> Vec<u8> {
    let DynImage::Png(mut png) = noted(image::ImageFormat::Png, block(None)) else {
        panic!("not a PNG")
    };
    change(png.chunks_mut());
    png.encoder().bytes().to_vec()
}

/// The checksum of the first piece of this kind no longer fits.
fn wrong_checksum(mut png: Vec<u8>, kind: &[u8; 4]) -> Vec<u8> {
    let at = png.windows(4).position(|part| part == kind).unwrap();
    let length = u32::from_be_bytes(png[at - 4..at].try_into().unwrap()) as usize;
    png[at + 4 + length] ^= 1;
    png
}

/// What macOS reads in the saved file.
fn seen_by_macos(file: &[u8], extension: &str) -> String {
    let dir = tempfile_dir(extension);
    let path = dir.join(format!("saved.{extension}"));
    std::fs::write(&path, file).unwrap();
    let mut sips = std::process::Command::new("/usr/bin/sips");
    for name in ["profile", "make", "creation"] {
        sips.args(["-g", name]);
    }
    let said = sips.arg(&path).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    String::from_utf8(said.stdout).unwrap()
}

fn tempfile_dir(name: &str) -> std::path::PathBuf {
    let own = (std::process::id(), std::thread::current().id());
    let dir = std::env::temp_dir().join(format!("cove-notes-{name}-{own:?}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn turned(file: &[u8], format: ImageFormat) -> Vec<u8> {
    let shown = decode(file, format).unwrap();
    let mut edits = crate::edit::EditStack::default();
    edits.push(crate::edit::Operation::Rotate(1));
    let edited: Frame = edits.apply(&shown.frames[0]);
    let format = SaveFormat::for_saving(format, false).unwrap();
    let saved = carry_metadata(file, encode(&edited, format).unwrap());
    let again = decode(&saved, ImageFormat::from_save(format)).unwrap();
    assert_eq!((again.width(), again.height()), (6, 8));
    saved
}

impl ImageFormat {
    fn from_save(format: SaveFormat) -> Self {
        match format {
            SaveFormat::Png => Self::Png,
            SaveFormat::Jpeg { .. } => Self::Jpeg,
            SaveFormat::WebP => Self::WebP,
            SaveFormat::Tiff => Self::Tiff,
            SaveFormat::Bmp => Self::Bmp,
            SaveFormat::Heic => Self::Heif,
        }
    }
}

#[test]
fn a_small_fault_costs_no_color_date_or_camera() {
    let text = PngChunk::new(*b"tEXt", Bytes::from_static(b"Title\0a scan"));
    let titled = png(|chunks| chunks.insert(1, text));
    let mut lists = crate::xmp::into_bytes(noted(image::ImageFormat::WebP, block(None)));
    lists.extend(b"seqt\x04\0\0\0kind");
    let length = lists.len() as u32 - 8;
    lists[4..8].copy_from_slice(&length.to_le_bytes());
    let tiff = {
        let plain = small(image::ImageFormat::Tiff);
        with_a_fault(crate::tiff_meta::carry(&block(Some(p3())), &plain).unwrap())
    };
    let jpeg = noted(image::ImageFormat::Jpeg, with_a_fault(block(None)));
    for (name, file, format) in [
        ("TIFF", tiff, ImageFormat::Tiff),
        ("JPEG", crate::xmp::into_bytes(jpeg), ImageFormat::Jpeg),
        ("text", wrong_checksum(titled, b"tEXt"), ImageFormat::Png),
        (
            "date",
            wrong_checksum(png(|_| {}), b"eXIf"),
            ImageFormat::Png,
        ),
        ("WebP", lists, ImageFormat::WebP),
    ] {
        assert_eq!(copy_only(&file, format), None, "{name}");
        let saved = turned(&file, format);
        let extension = SaveFormat::for_saving(format, false).unwrap().extension();
        let seen = seen_by_macos(&saved, extension);
        for wanted in ["Display P3", "Prevcam", DATE] {
            assert!(seen.contains(wanted), "{name}: {wanted} in {seen}");
        }
        assert_eq!(copy_only(&saved, format), None, "{name} once saved");
    }
}

#[test]
fn a_png_profile_that_cannot_be_read_is_said_and_stops_nothing() {
    let packed = |length: usize| {
        let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        out.write_all(&vec![0; length]).unwrap();
        [b"icc\0\0".to_vec(), out.finish().unwrap()].concat()
    };
    for contents in [
        Vec::new(),
        b"icc".to_vec(),
        b"icc\0".to_vec(),
        b"icc\0\0not packed".to_vec(),
        packed(20 << 20),
    ] {
        let file = png(|chunks| {
            chunks.retain(|chunk| &chunk.kind() != b"iCCP");
            chunks.insert(1, PngChunk::new(*b"iCCP", contents.into()));
        });
        assert_eq!(copy_only(&file, ImageFormat::Png), Some(CopyOnly::Notes));
        let seen = seen_by_macos(&turned(&file, ImageFormat::Png), "png");
        assert!(seen.contains(DATE), "{seen}");
    }
    let without = png(|chunks| chunks.retain(|chunk| &chunk.kind() != b"iCCP"));
    assert_eq!(copy_only(&without, ImageFormat::Png), None);
}

#[test]
fn notes_that_cannot_be_kept_make_a_copy_the_only_way() {
    let with =
        |block: &[u8]| crate::xmp::into_bytes(noted(image::ImageFormat::Jpeg, block.to_vec()));
    let jpeg = |file: &[u8]| copy_only(file, ImageFormat::Jpeg);
    assert_eq!(jpeg(&with(&block(None))), None);
    assert_eq!(jpeg(&with(&[0; 40])), None, "an empty block has nothing");
    assert_eq!(jpeg(&with(b"no notes at all")), Some(CopyOnly::Notes));

    let twice = |second: &[u8]| {
        let packet = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x='adobe:ns:meta/'/>";
        let DynImage::Jpeg(mut jpeg) = noted(image::ImageFormat::Jpeg, block(None)) else {
            panic!("not a JPEG")
        };
        for contents in [&packet[..], second] {
            let contents = Bytes::copy_from_slice(contents);
            let segment = JpegSegment::new_with_contents(0xe1, contents);
            jpeg.segments_mut().insert(1, segment);
        }
        jpeg.encoder().bytes().to_vec()
    };
    assert_eq!(jpeg(&twice(b"something else")), None);
    let packet = b"http://ns.adobe.com/xap/1.0/\0<other/>";
    assert_eq!(jpeg(&twice(packet)), Some(CopyOnly::Notes));
}

#[test]
fn layers_and_the_large_kind_of_tiff_are_never_written_over() {
    use tiff::encoder::{TiffEncoder, colortype::RGB8};
    let write = |big: bool, tag: Option<u16>| {
        let mut out = Cursor::new(Vec::new());
        let pixels = [90; 8 * 6 * 3];
        macro_rules! page {
            ($encoder:expr) => {{
                let mut encoder = $encoder.unwrap();
                let mut page = encoder.new_image::<RGB8>(8, 6).unwrap();
                let profile = tiff::tags::Tag::IccProfile;
                page.encoder().write_tag(profile, &p3()[..]).unwrap();
                if let Some(tag) = tag {
                    let tag = tiff::tags::Tag::from_u16_exhaustive(tag);
                    page.encoder().write_tag(tag, &b"8BIM of it"[..]).unwrap();
                }
                page.write_data(&pixels).unwrap();
            }};
        }
        if big {
            page!(TiffEncoder::new_big(&mut out));
        } else {
            page!(TiffEncoder::new(&mut out));
        }
        out.into_inner()
    };
    let said = |file: &[u8]| copy_only(file, ImageFormat::Tiff);
    assert_eq!(said(&write(false, None)), None);
    assert_eq!(said(&write(false, Some(34377))), None);
    assert_eq!(said(&write(false, Some(37724))), Some(CopyOnly::Layers));
    let big = write(true, None);
    assert_eq!(said(&big), Some(CopyOnly::Notes));
    let seen = seen_by_macos(&turned(&big, ImageFormat::Tiff), "tiff");
    assert!(seen.contains("Display P3"), "{seen}");
}

/// A gray TIFF of one dot with its camera, and further tags from `first` on,
/// all of this type. They name the same `length` bytes.
fn tagged(first: u16, count: u16, kind: u16, length: u32) -> Vec<u8> {
    let picture = [
        (256, 1),
        (257, 1),
        (258, 8),
        (259, 1),
        (262, 1),
        (273, 0),
        (277, 1),
        (278, 1),
        (279, 1),
    ];
    let end = 8 + 2 + 12 * (10 + u32::from(count)) + 4;
    let mut file = b"II*\0\x08\0\0\0".to_vec();
    file.extend((10 + count).to_le_bytes());
    let mut entry = |tag: u16, kind: u16, length: u32, value: u32| {
        file.extend([tag.to_le_bytes(), kind.to_le_bytes()].concat());
        file.extend([length.to_le_bytes(), value.to_le_bytes()].concat());
    };
    for (tag, value) in picture {
        entry(tag, 4, 1, if tag == 273 { end } else { value });
        if tag == 262 {
            entry(271, 2, 4, u32::from_le_bytes(*b"Cam\0"));
        }
    }
    for tag in 0..count {
        entry(first + tag, kind, length, end);
    }
    file.extend([0; 4]);
    file.resize((end + length) as usize, 90);
    file
}

#[test]
fn a_tiff_whose_tags_cannot_be_written_again_is_only_copied() {
    let camera = |file: &[u8]| {
        let frame = decode(file, ImageFormat::Tiff).unwrap().frames.remove(0);
        let new = encode(&frame, SaveFormat::Tiff).unwrap();
        let saved = carry_metadata(file, new);
        saved.windows(4).any(|part| part == b"Cam\0")
    };
    let plain = tagged(0xC000, 3, 1, 9);
    assert!(camera(&plain));
    assert_eq!(copy_only(&plain, ImageFormat::Tiff), None);
    // More than the reader takes, a type it does not know, and notes about
    // the camera or the place that it cannot read.
    let many = tagged(0xC000, 80, 1, 1 << 20);
    assert!(!camera(&many));
    let notes = [(34665, 13), (34665, 4), (34853, 4)].map(|(tag, kind)| tagged(tag, 1, kind, 1));
    for lost in [many, tagged(0xC000, 1, 13, 1)].into_iter().chain(notes) {
        assert_eq!(copy_only(&lost, ImageFormat::Tiff), Some(CopyOnly::Notes));
    }
}

/// As a phone writes it: signature, byte order, one list, and a value whose
/// place is counted from the signature. `far` puts that place outside.
fn makers_notes(signature: &[u8], far: bool) -> Vec<u8> {
    let start = signature.len() as u32;
    let place = if far { 60_000 } else { start + 2 + 12 + 4 };
    let mut notes = signature.to_vec();
    notes.extend(1u16.to_be_bytes());
    notes.extend([0, 0x11, 0, 2]);
    notes.extend(37u32.to_be_bytes());
    notes.extend(place.to_be_bytes());
    notes.extend([0; 4]);
    notes.extend(b"3F2504E0-4F89-11D3-9A0C-0305E82C3301\0");
    notes
}

fn phone_photo(notes: &[u8], further: &[u8]) -> Vec<u8> {
    let text = |text: &str| Value::Ascii(vec![text.into()]);
    let fields = [
        (Tag::Make, text("Prevcam")),
        (Tag::DateTime, text(DATE)),
        (Tag::DateTimeOriginal, text(DATE)),
        (Tag::MakerNote, Value::Undefined(notes.to_vec(), 0)),
    ]
    .map(|(tag, value)| Field {
        tag,
        ifd_num: In::PRIMARY,
        value,
    });
    let mut writer = Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut block = Cursor::new(Vec::new());
    writer.write(&mut block, false).unwrap();
    let mut photo = noted(image::ImageFormat::Jpeg, block.into_inner());
    let packet = format!(
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF \
         xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:Description \
         xmlns:xmpNote='http://ns.adobe.com/xmp/note/' xmpNote:HasExtendedXMP='{NUMBER}'/>\
         </rdf:RDF></x:xmpmeta>"
    );
    assert!(crate::xmp::set_packet(&mut photo, packet.as_bytes()));
    let DynImage::Jpeg(mut jpeg) = photo else {
        panic!("not a JPEG")
    };
    let segments = further_segments(further);
    jpeg.segments_mut().splice(1..1, segments);
    crate::xmp::into_bytes(DynImage::Jpeg(jpeg))
}

const NUMBER: &str = "0123456789ABCDEF0123456789ABCDEF";

fn further_segments(further: &[u8]) -> Vec<JpegSegment> {
    let half = further.len() / 2;
    [(0, &further[..half]), (half, &further[half..])]
        .map(|(at, part)| {
            let [whole, at] = [further.len(), at].map(|n| (n as u32).to_be_bytes());
            let name = b"http://ns.adobe.com/xmp/extension/\0";
            let contents = [&name[..], NUMBER.as_bytes(), &whole, &at, part].concat();
            JpegSegment::new_with_contents(0xe1, contents.into())
        })
        .into()
}

fn further_of(file: &[u8]) -> Vec<u8> {
    crate::xmp::further_on(&crate::xmp::open(file.to_vec()).unwrap()).unwrap()
}

fn maker_of(file: &[u8]) -> Option<Vec<u8>> {
    let block = exif(&open(file).unwrap()).unwrap();
    let block = crate::exif_read::block(block.into()).unwrap();
    match &block.get_field(Tag::MakerNote, In::PRIMARY)?.value {
        Value::Undefined(notes, _) => Some(notes.clone()),
        _ => None,
    }
}

const APPLE: &[u8] = b"Apple iOS\0\0\x01MM";
const LONG: &[u8] = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><History xmlns='made-up/'>\
                     a long list of steps</History></x:xmpmeta>";

#[test]
fn a_phone_photo_keeps_the_makers_notes_and_the_rest_of_its_captions() {
    let notes = makers_notes(APPLE, false);
    let photo = phone_photo(&notes, LONG);
    assert_eq!(maker_of(&photo).as_ref(), Some(&notes));
    let mut saved = photo;
    for _ in 0..2 {
        assert_eq!(copy_only(&saved, ImageFormat::Jpeg), None);
        let shown = decode(&saved, ImageFormat::Jpeg).unwrap();
        let mut edits = crate::edit::EditStack::default();
        edits.push(crate::edit::Operation::Rotate(1));
        let format = SaveFormat::Jpeg { quality: 92 };
        let edited = encode(&edits.apply(&shown.frames[0]), format).unwrap();
        saved = carry_metadata(&saved, edited);
        assert_eq!(maker_of(&saved).as_ref(), Some(&notes));
        assert_eq!(further_of(&saved), LONG);
        let packet = crate::xmp::extract(&saved).unwrap();
        assert!(String::from_utf8(packet).unwrap().contains(NUMBER));
        let seen = seen_by_macos(&saved, "jpg");
        for wanted in ["Display P3", "Prevcam", DATE] {
            assert!(seen.contains(wanted), "{wanted} in {seen}");
        }
    }
}

#[test]
fn makers_notes_that_would_not_fit_are_left_out_as_before() {
    let mut with_picture = makers_notes(APPLE, false);
    with_picture.extend(b"\xff\xd8\xff\xe0");
    for notes in [
        makers_notes(APPLE, true),
        makers_notes(b"Nikon\0\x02\x10\0\0MM\0\x2a", false),
        makers_notes(b"Canon", false),
        with_picture,
        APPLE.to_vec(),
    ] {
        let saved = turned(&phone_photo(&notes, LONG), ImageFormat::Jpeg);
        assert_eq!(maker_of(&saved), None);
        let seen = seen_by_macos(&saved, "jpg");
        assert!(seen.contains("Prevcam") && seen.contains(DATE), "{seen}");
    }
    let mut fuji = b"FUJIFILM\x0c\0\0\0\x01\0\0\x10\x02\0\x08\0\0\0\x1e\0\0\0".to_vec();
    fuji.extend(b"\0\0\0\0NORMAL \0");
    let saved = turned(&phone_photo(&fuji, LONG), ImageFormat::Jpeg);
    assert_eq!(maker_of(&saved), Some(fuji));
}

#[test]
fn makers_notes_never_push_out_the_date() {
    let mut notes = makers_notes(APPLE, false);
    notes.resize(65_300, 7);
    let most = notes.len();
    let photo = phone_photo(&notes, LONG);
    let block = exif(&open(&photo).unwrap()).unwrap();
    let kept = crate::tiff_meta::edited_exif(&block, most).unwrap();
    let kept = crate::exif_read::block(kept).unwrap();
    assert!(kept.get_field(Tag::MakerNote, In::PRIMARY).is_none());
    assert!(kept.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_some());
}

#[test]
fn an_untouched_picture_in_the_captions_does_not_follow_an_edited_photo() {
    let notes = makers_notes(APPLE, false);
    let long = "A".repeat(3000);
    for data in ["/9j/4AAQSkZJRg", "iVBORw0KGgo", long.as_str()] {
        let further = format!("<m xmlns:g='made-up/'><g:Data>{data}</g:Data></m>");
        let saved = turned(&phone_photo(&notes, further.as_bytes()), ImageFormat::Jpeg);
        assert_eq!(further_of(&saved), b"");
        assert_eq!(maker_of(&saved).as_ref(), Some(&notes));
    }
}

#[test]
fn a_caption_that_goes_on_in_the_second_part_is_not_half_changed() {
    use crate::metadata::{read, set_description_and_keywords, supports_xmp};
    let notes = makers_notes(APPLE, false);
    let photo = phone_photo(&notes, LONG);
    let named = set_description_and_keywords(photo, Some("Lab 3"), &[]).unwrap();
    assert_eq!(read(&named).description.as_deref(), Some("Lab 3"));
    assert_eq!(further_of(&named), LONG);
    let further =
        b"<m xmlns:dc='http://purl.org/dc/elements/1.1/'><dc:subject>old</dc:subject></m>";
    let photo = phone_photo(&notes, further);
    assert!(!supports_xmp(photo.clone()));
    assert!(set_description_and_keywords(photo, Some("Lab 3"), &[]).is_err());
}

#[test]
fn an_edited_jpeg_or_png_keeps_captions_comments_and_print_size() {
    let resource = |number: u16, contents: &[u8]| {
        let length = (contents.len() as u32).to_be_bytes();
        [
            b"8BIM",
            &number.to_be_bytes()[..],
            &[0, 0],
            &length,
            contents,
        ]
        .concat()
    };
    let resources = [
        resource(0x0404, b"\x1c\x02\x78\0\x07At dusk"),
        resource(0x040c, b"the photo as it was!"),
        resource(0x03ed, &[1, 44, 0, 0, 0, 1, 0, 1]),
    ]
    .concat();
    let plain = small(image::ImageFormat::Jpeg);
    let Some(DynImage::Jpeg(mut jpeg)) = crate::xmp::open(plain.clone()) else {
        panic!("not a JPEG")
    };
    let mut head = jpeg.segments()[0].contents().to_vec();
    head[JFIF_SIZE].copy_from_slice(&[1, 1, 44, 1, 44]);
    jpeg.segments_mut()[0] = JpegSegment::new_with_contents(markers::APP0, head.into());
    for (marker, contents) in [
        (markers::COM, b"Row 3, seat 2".to_vec()),
        (
            markers::APP13,
            [b"Photoshop 3.0\0", &resources[..]].concat(),
        ),
    ] {
        let segment = JpegSegment::new_with_contents(marker, contents.into());
        jpeg.segments_mut().insert(1, segment);
    }
    let jpeg = jpeg.encoder().bytes().to_vec();
    assert_eq!(copy_only(&jpeg, ImageFormat::Jpeg), None);
    let saved = turned(&jpeg, ImageFormat::Jpeg);
    let holds = |file: &[u8], text: &[u8]| file.windows(text.len()).any(|part| part == text);
    assert!(holds(&saved, b"Row 3, seat 2") && holds(&saved, b"At dusk"));
    assert!(!holds(&saved, b"the photo as it was!"));
    let dots = |file: &[u8], format| decode(file, format).unwrap().frames;
    let bare = turned(&plain, ImageFormat::Jpeg);
    assert!(dots(&saved, ImageFormat::Jpeg) == dots(&bare, ImageFormat::Jpeg));

    let hex: String = resources.iter().map(|byte| format!("{byte:02x}")).collect();
    let old = format!(
        "Raw profile type iptc\0\niptc\n{:8}\n{hex}\n",
        resources.len()
    );
    let size = [&11811u32.to_be_bytes()[..], &11811u32.to_be_bytes(), &[1]].concat();
    let pieces: [(&[u8; 4], &[u8]); 5] = [
        (b"gAMA", &100_000u32.to_be_bytes()),
        (b"cICP", &[12, 13, 0, 1]),
        (b"pHYs", &size),
        (b"tEXt", b"Title\0a scan"),
        (b"tEXt", old.as_bytes()),
    ];
    let with = |pieces: &[(&[u8; 4], &[u8])]| {
        let Some(DynImage::Png(mut png)) = crate::xmp::open(small(image::ImageFormat::Png)) else {
            panic!("not a PNG")
        };
        for (kind, contents) in pieces {
            let chunk = PngChunk::new(**kind, Bytes::copy_from_slice(contents));
            png.chunks_mut().insert(1, chunk);
        }
        png.encoder().bytes().to_vec()
    };
    let png = with(&pieces);
    let saved_png = turned(&png, ImageFormat::Png);
    let bare = turned(&with(&[]), ImageFormat::Png);
    assert!(dots(&saved_png, ImageFormat::Png) == dots(&bare, ImageFormat::Png));
    let kept = crate::xmp::open(saved_png.clone()).unwrap();
    let DynImage::Png(chunks) = &kept else {
        panic!("not a PNG")
    };
    for (kind, contents) in &pieces[..4] {
        let chunk = chunks.chunk_by_type(**kind);
        assert_eq!(chunk.map(|chunk| &chunk.contents()[..]), Some(*contents));
        let place = |kind: &[u8; 4]| chunks.chunks().iter().position(|c| &c.kind() == kind);
        assert!(place(kind) < place(b"IDAT"));
    }
    let captions = from_text(&kept, |details| details.starts_with(b"8BIM")).unwrap();
    assert!(holds(&captions, b"At dusk") && !holds(&captions, b"as it was"));

    let sips = |file: &[u8], extension: &str| {
        let path = tempfile_dir(extension).join(format!("sized.{extension}"));
        std::fs::write(&path, file).unwrap();
        let mut sips = std::process::Command::new("/usr/bin/sips");
        let said = sips.args(["-g", "dpiWidth"]).arg(&path).output().unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        String::from_utf8(said.stdout).unwrap()
    };
    for (file, extension) in [(&saved, "jpg"), (&saved_png, "png")] {
        let said = sips(file, extension);
        assert!(
            said.contains("dpiWidth: 300") || said.contains("299.9"),
            "{said}"
        );
    }
}

#[test]
fn a_png_whose_old_captions_cannot_be_read_is_only_copied() {
    let words = |cut: usize| {
        let mut resources = b"8BIM\x04\x04\0\0\0\0\0\x0a\x1c\x02\x78\0\x05Beach".to_vec();
        resources.truncate(resources.len() - cut);
        let digits: String = resources.iter().map(|b| format!("{b:02x}")).collect();
        let text = format!("\niptc\n{:8}\n{digits}\n", resources.len());
        let name = "Raw profile type iptc";
        let text = crate::xmp::png_text_contents(*b"zTXt", name, text.as_bytes());
        png(|chunks| chunks.insert(1, PngChunk::new(*b"zTXt", text.into())))
    };
    assert_eq!(copy_only(&words(0), ImageFormat::Png), None);
    assert_eq!(
        copy_only(&words(3), ImageFormat::Png),
        Some(CopyOnly::Notes)
    );
}
