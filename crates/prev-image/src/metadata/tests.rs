use std::io::Cursor;

use super::*;
use crate::decode::Frame;
use crate::encode::{SaveFormat, encode};
use crate::exif_edit::fixture;
use img_parts::ImageEXIF;
use std::time::Duration;

fn jpeg() -> Vec<u8> {
    let frame = Frame {
        width: 4,
        height: 4,
        pixels: vec![128; 64],
        delay: Duration::ZERO,
    };
    encode(&frame, SaveFormat::Jpeg { quality: 90 }).unwrap()
}

fn with_gps(file: Vec<u8>) -> Vec<u8> {
    let mut image = crate::xmp::open(file).unwrap();
    image.set_exif(Some(crate::exif_edit::fixture::exif(1).into()));
    crate::xmp::into_bytes(image)
}

#[test]
fn reads_exif_fields_and_location() {
    let details = read(&with_gps(jpeg()));
    assert!(
        details
            .fields
            .iter()
            .any(|field| field.label == Label::Make
                && field.value == Value::Text("prevcam".into())),
        "{details:?}"
    );
    let (latitude, longitude) = details.location.unwrap();
    assert!((latitude - 52.5).abs() < 1e-6 && (longitude + 13.4).abs() < 1e-6);
}

#[test]
fn removes_location_from_exif_and_xmp() {
    let packet = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description \
         xmlns:exif=\"{EXIF_NS}\" exif:GPSLatitude=\"52,30.0N\" exif:ExposureTime=\"1/200\">\
         <exif:GPSLongitude>13,24.0W</exif:GPSLongitude></rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    let file = crate::xmp::embed(with_gps(jpeg()), packet.as_bytes());
    assert!(read(&file).location.is_some());
    let cleaned = remove_location(file).unwrap();
    let details = read(&cleaned);
    assert_eq!(details.location, None);
    assert!(
        details
            .fields
            .iter()
            .any(|field| field.label == Label::Make),
        "other EXIF kept"
    );
    let xmp = String::from_utf8(crate::xmp::extract(&cleaned).unwrap()).unwrap();
    assert!(
        !xmp.contains("GPS") && xmp.contains("ExposureTime"),
        "{xmp}"
    );
    assert!(crate::decode::decode(&cleaned, crate::ImageFormat::Jpeg).is_ok());
}

#[test]
fn writes_keywords_and_description() {
    let keywords = vec!["holiday".to_owned(), "a < b & c".to_owned()];
    let file = set_description_and_keywords(jpeg(), Some("Beach at dusk"), &keywords).unwrap();
    let details = read(&file);
    assert_eq!(details.keywords, keywords);
    assert_eq!(details.description.as_deref(), Some("Beach at dusk"));

    let replaced = set_description_and_keywords(file, None, &["one".to_owned()]).unwrap();
    let details = read(&replaced);
    assert_eq!(details.keywords, vec!["one"]);
    assert_eq!(details.description, None);
}

#[test]
fn keeps_other_xmp_properties() {
    let packet = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description \
         xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\" crs:Exposure2012=\"+0.50\"/>\
         </rdf:RDF></x:xmpmeta>"
    );
    let file = crate::xmp::embed(jpeg(), packet.as_bytes());
    let updated = set_description_and_keywords(file, Some("kept"), &[]).unwrap();
    let xmp = String::from_utf8(crate::xmp::extract(&updated).unwrap()).unwrap();
    assert!(xmp.contains("crs:Exposure2012=\"+0.50\""), "{xmp}");
    assert_eq!(read(&updated).description.as_deref(), Some("kept"));
}

#[test]
fn unsupported_containers_are_refused() {
    let frame = Frame {
        width: 2,
        height: 2,
        pixels: vec![9; 16],
        delay: Duration::ZERO,
    };
    let tiff = encode(&frame, SaveFormat::Tiff).unwrap();
    assert!(!supports_xmp(tiff.clone()));
    assert!(set_description_and_keywords(tiff, Some("x"), &[]).is_err());
}
#[test]
fn a_webp_keyword_edit_preserves_alpha_and_other_notes() {
    let mut file = Cursor::new(Vec::new());
    let pixels = image::RgbaImage::from_pixel(11, 7, image::Rgba([5, 11, 17, 43]));
    pixels
        .write_to(&mut file, image::ImageFormat::WebP)
        .unwrap();
    let file =
        set_description_and_keywords(file.into_inner(), Some("diagram"), &["lab".into()]).unwrap();
    assert_eq!(read(&file).keywords, ["lab"]);
    assert_eq!(read(&file).description.as_deref(), Some("diagram"));
    assert!(image::load_from_memory(&file).unwrap().into_rgba8() == pixels);
    assert_eq!(&file[12..16], b"VP8X");
    assert_eq!(file[20] & 0x14, 0x14);
    assert!(set_description_and_keywords(jpeg(), Some(&"x".repeat(70_000)), &[]).is_err());
}

#[test]
fn keywords_need_a_writable_description() {
    assert!(supports_xmp(jpeg()));
    let file = crate::xmp::embed(jpeg(), b"<nothing/>");
    assert!(!supports_xmp(file.clone()));
    assert!(set_description_and_keywords(file, None, &["lab".into()]).is_err());
}

#[test]
fn a_quoted_bracket_does_not_end_the_description_tag() {
    for (value, end) in [
        ("\"A > B's\"", "/>"),
        ("'C > \"D\"'", "></rdf:Description>"),
    ] {
        let packet = format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description \
             xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmp:CreatorTool={value}{end}\
             </rdf:RDF></x:xmpmeta>"
        );
        let file = crate::xmp::embed(jpeg(), packet.as_bytes());
        let updated = set_description_and_keywords(file, Some("kept"), &["lab".into()]).unwrap();
        let xmp = String::from_utf8(crate::xmp::extract(&updated).unwrap()).unwrap();
        assert!(xmp.contains(value), "{xmp}");
        assert_eq!(read(&updated).description.as_deref(), Some("kept"));
        assert_eq!(read(&updated).keywords, ["lab"]);
    }
}

#[test]
fn a_location_in_a_second_webp_note_is_not_called_gone() {
    use img_parts::riff::{RiffChunk, RiffContent};
    use img_parts::webp::CHUNK_XMP;
    let mut file = Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4)
        .write_to(&mut file, image::ImageFormat::WebP)
        .unwrap();
    let file = crate::xmp::embed(file.into_inner(), b"<nothing/>");
    assert_eq!(remove_location(file.clone()).unwrap(), file);
    let second =
        format!("<m xmlns:exif='{EXIF_NS}'><exif:GPSLatitude>52,30.0N</exif:GPSLatitude></m>");
    let Some(DynImage::WebP(mut webp)) = crate::xmp::open(file) else {
        panic!("not a WebP")
    };
    let content = RiffContent::Data(second.into_bytes().into());
    webp.chunks_mut().push(RiffChunk::new(CHUNK_XMP, content));
    let file = webp.encoder().bytes().to_vec();
    assert!(remove_location(file.clone()).is_err());
    assert!(set_description_and_keywords(file, None, &["x".into()]).is_err());
}

fn place_packet(latitude: &str, longitude: &str) -> String {
    format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description \
         xmlns:exif=\"{EXIF_NS}\" exif:GPSLatitude=\"{latitude}\" exif:GPSLongitude=\"{longitude}\"/>\
         </rdf:RDF></x:xmpmeta>"
    )
}

#[test]
fn a_place_written_in_seconds_is_shown_and_removed() {
    for (latitude, longitude) in [("52,30.0N", "13,24.0W"), ("52,30,0N", "13,24,0W")] {
        let packet = place_packet(latitude, longitude);
        let file = crate::xmp::embed(jpeg(), packet.as_bytes());
        let (north, east) = read(&file).location.expect(latitude);
        assert!((north - 52.5).abs() < 1e-6 && (east + 13.4).abs() < 1e-6);
        assert_eq!(read(&remove_location(file).unwrap()).location, None);
    }
}

/// A scanner's file of several pages can name a place on any of them, in the
/// EXIF fields or in the packet of notes.
#[test]
fn a_place_on_a_later_page_of_a_tiff_is_shown_and_removed() {
    // A first page with no notes, before the directory that has them.
    let behind_a_page = |mut tiff: Vec<u8>, first: u32| {
        let page = tiff.len() as u32;
        tiff[4..8].copy_from_slice(&page.to_le_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&first.to_le_bytes());
        tiff
    };
    let packet = place_packet("52,30.0N", "13,24.0W");
    let mut noted = b"II*\0\x08\0\0\0\x01\0\xbc\x02\x01\0".to_vec();
    noted.extend_from_slice(&(packet.len() as u32).to_le_bytes());
    noted.extend_from_slice(&26u32.to_le_bytes());
    noted.extend_from_slice(&[0; 4]);
    noted.extend_from_slice(packet.as_bytes());
    for file in [behind_a_page(fixture::exif(1), 8), behind_a_page(noted, 8)] {
        let (north, _) = read(&file).location.expect("a place on page 2");
        assert!((north - 52.5).abs() < 1e-6);
        let cleaned = remove_location(file.clone()).unwrap();
        assert_eq!(cleaned.len(), file.len());
        assert_eq!(read(&cleaned).location, None);
        assert!(!String::from_utf8_lossy(&cleaned).contains("GPS"));
    }
}

/// macOS's own converter writes the photo, notes and all, as an iPhone does.
fn heic_with_gps() -> Vec<u8> {
    let own = (std::process::id(), std::thread::current().id());
    let dir = std::env::temp_dir().join(format!("cove-heic-place-{own:?}"));
    std::fs::create_dir_all(&dir).unwrap();
    let [from, to] = ["photo.jpg", "photo.heic"].map(|name| dir.join(name));
    let frame = Frame {
        width: 64,
        height: 48,
        pixels: [90, 140, 60, 255].repeat(64 * 48),
        delay: Duration::ZERO,
    };
    let photo = encode(&frame, SaveFormat::Jpeg { quality: 90 }).unwrap();
    std::fs::write(&from, with_gps(photo)).unwrap();
    let made = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "heic"])
        .arg(&from)
        .arg("--out")
        .arg(&to)
        .output()
        .unwrap();
    assert!(made.status.success());
    let heic = std::fs::read(&to).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    heic
}

fn camera(details: &Details) -> Option<&Value> {
    let mut fields = details.fields.iter();
    fields
        .find(|field| field.label == Label::Make)
        .map(|field| &field.value)
}

#[test]
fn an_iphone_photo_loses_its_place_and_nothing_else() {
    let photo = heic_with_gps();
    let before = read(&photo);
    assert!(before.location.is_some());
    let names_a_place = |file: &[u8]| {
        let file = std::sync::Arc::new(file.to_vec());
        crate::apple::names_a_place(&file)
    };
    assert_eq!(names_a_place(&photo), Some(true));

    let cleaned = remove_location(photo.clone()).unwrap();
    assert_eq!(read(&cleaned).location, None);
    assert_eq!(names_a_place(&cleaned), Some(false));
    assert!(camera(&before).is_some());
    assert_eq!(camera(&read(&cleaned)), camera(&before));
    let latitude: Vec<u8> = fixture::LATITUDE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    let little: Vec<u8> = fixture::LATITUDE
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    for place in [latitude, little] {
        assert!(!cleaned.windows(place.len()).any(|part| part == place));
    }
    // Nothing was encoded again.
    let decode = |file: &[u8]| crate::decode::decode(file, crate::ImageFormat::Heif).unwrap();
    assert_eq!(decode(&cleaned).frames, decode(&photo).frames);
    assert_eq!(remove_location(cleaned.clone()).unwrap(), cleaned);
}

#[test]
fn an_exported_iphone_photo_keeps_its_camera_and_not_its_place() {
    let photo = heic_with_gps();
    let wanted = read(&photo);
    let frame = crate::decode::decode(&photo, crate::ImageFormat::Heif).unwrap();
    for format in [
        SaveFormat::Jpeg { quality: 90 },
        SaveFormat::Png,
        SaveFormat::WebP,
    ] {
        let exported = encode(&frame.frames[0], format).unwrap();
        let exported = crate::encode::carry_metadata(&photo, exported);
        let details = read(&exported);
        assert!(camera(&details).is_some(), "{format:?}");
        assert_eq!(camera(&details), camera(&wanted), "{format:?}");
        assert_eq!(details.location, None, "{format:?}");
        assert!(!String::from_utf8_lossy(&exported).contains("GPS"));
    }
}

fn with_block(file: Vec<u8>, block: Vec<u8>) -> Vec<u8> {
    let mut image = crate::xmp::open(file).unwrap();
    image.set_exif(Some(block.into()));
    crate::xmp::into_bytes(image)
}

fn png() -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4)
        .write_to(&mut file, image::ImageFormat::Png)
        .unwrap();
    file.into_inner()
}

fn found_by_macos(file: &[u8]) -> Option<bool> {
    crate::apple::names_a_place(&std::sync::Arc::new(file.to_vec()))
}

#[test]
fn a_place_in_notes_with_a_fault_is_shown_and_removed() {
    let mut fault = fixture::exif(1);
    let after_the_list = 58 + 2 + 4 * 12;
    fault[after_the_list..after_the_list + 4].copy_from_slice(&1u32.to_le_bytes());
    let mut no_seconds = fixture::exif(1);
    let seconds = no_seconds.len() - 24 - 8;
    no_seconds[seconds..seconds + 8].fill(0);
    let mut checksum = with_block(png(), fixture::exif(1));
    let at = checksum.windows(4).position(|p| p == b"eXIf").unwrap();
    checksum[at + 4 + fixture::exif(1).len()] ^= 1;
    for (name, file) in [
        ("list", with_block(jpeg(), fault)),
        ("seconds", with_block(jpeg(), no_seconds)),
        ("checksum", checksum),
    ] {
        let details = read(&file);
        let (north, west) = details.location.expect(name);
        assert!((north - 52.5).abs() < 1e-6 && (west + 13.4).abs() < 1e-6);
        assert_eq!(details.unsure, None, "{name}");
        let cleaned = remove_location(file).unwrap();
        let details = read(&cleaned);
        assert_eq!((details.location, details.unsure), (None, None), "{name}");
        assert_eq!(camera(&details), Some(&Value::Text("prevcam".into())));
        assert_eq!(found_by_macos(&cleaned), Some(false), "{name}");
    }
}

#[test]
fn notes_that_cannot_be_read_are_never_called_free_of_a_place() {
    let garbage = with_block(jpeg(), b"no notes at all".to_vec());
    let mut far = fixture::exif(1);
    let latitude = 58 + 2 + 12 + 8;
    far[latitude..latitude + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let far = with_block(jpeg(), far);
    let packet = crate::xmp::embed(jpeg(), b"<broken GPSLatitude='52,30.0N'");
    for file in [Vec::new(), garbage, far, packet] {
        let details = read(&file);
        assert_eq!(details.location, None);
        assert!(details.unsure.is_some());
    }
}

#[test]
fn a_photo_without_a_place_says_so() {
    let mut no_fix = fixture::exif(1);
    let values = no_fix.len() - 48;
    no_fix[values..].fill(0);
    let mut plain = fixture::exif(1);
    crate::exif_edit::remove_gps(&mut plain).unwrap();
    let mut gif = Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4)
        .write_to(&mut gif, image::ImageFormat::Gif)
        .unwrap();
    for (name, file) in [
        ("JPEG", jpeg()),
        ("PNG", png()),
        ("no fix", with_block(jpeg(), no_fix)),
        ("camera", with_block(jpeg(), plain)),
        ("empty block", with_block(jpeg(), vec![0; 30])),
        ("caption", crate::xmp::embed(jpeg(), b"<broken")),
        ("GIF", gif.into_inner()),
        (
            "drawing",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        ),
    ] {
        let details = read(&file);
        assert_eq!((details.location, details.unsure), (None, None), "{name}");
    }
}

#[test]
fn a_deleted_caption_does_not_come_back_from_the_camera() {
    let field = |tag, text: &str| exif::Field {
        tag,
        ifd_num: exif::In::PRIMARY,
        value: exif::Value::Ascii(vec![text.into()]),
    };
    let fields = [
        field(exif::Tag::Make, "prevcam"),
        field(exif::Tag::ImageDescription, "Name of a student"),
        field(exif::Tag::DateTimeOriginal, "2024:05:06 07:08:09"),
    ];
    let mut writer = exif::experimental::Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut block = Cursor::new(Vec::new());
    writer.write(&mut block, true).unwrap();
    let block = block.into_inner();
    for file in [jpeg(), png()] {
        let file = with_block(file, block.clone());
        let caption = |file: &[u8]| read(file).description;
        assert_eq!(caption(&file).as_deref(), Some("Name of a student"));
        let named = set_description_and_keywords(file.clone(), Some("New"), &[]).unwrap();
        assert_eq!(caption(&named).as_deref(), Some("New"));
        let emptied = set_description_and_keywords(named, None, &["lab".into()]).unwrap();
        let details = read(&emptied);
        assert_eq!(details.description, None);
        assert_eq!(details.keywords, ["lab"]);
        assert_eq!(camera(&details), Some(&Value::Text("prevcam".into())));
        let dated = |field: &MetaField| field.label == Label::DateTaken;
        assert!(details.fields.iter().any(dated));
        assert!(!String::from_utf8_lossy(&emptied).contains("student"));
        assert_eq!(remove_location(emptied.clone()).unwrap(), emptied);
    }
}

/// IPTC fields in Photoshop's resources, beside a print size.
fn resources() -> Vec<u8> {
    let field = |number: u8, text: &str| {
        [&[0x1c, 2, number, 0, text.len() as u8], text.as_bytes()].concat()
    };
    let captions = [
        field(90, "Paris"),
        field(120, "At dusk"),
        field(101, "Peru"),
    ]
    .concat();
    let one = |number: u16, contents: &[u8]| {
        let mut out = [b"8BIM", &number.to_be_bytes()[..], &[0, 0]].concat();
        out.extend((contents.len() as u32).to_be_bytes());
        out.extend(contents);
        out.resize(out.len().next_multiple_of(2), 0);
        out
    };
    [
        one(0x03ed, &[0, 72, 0, 0, 0, 1, 0, 1]),
        one(0x0404, &captions),
    ]
    .concat()
}

fn holds(file: &[u8], text: &[u8]) -> bool {
    file.windows(text.len()).any(|part| part == text)
}

#[test]
fn photo_details_are_cleared_wherever_a_file_keeps_them() {
    use img_parts::jpeg::{JpegSegment, markers::APP13};
    use img_parts::png::PngChunk;
    let packet = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description \
         xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\" photoshop:City=\"Paris\" \
         photoshop:Headline=\"Beach\" xmlns:e=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\">\
         <e:LocationShown><rdf:Bag><rdf:li e:CountryName=\"Peru\"/></rdf:Bag></e:LocationShown>\
         </rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    let Some(DynImage::Jpeg(mut worded)) =
        crate::xmp::open(crate::xmp::embed(jpeg(), packet.as_bytes()))
    else {
        panic!("not a JPEG")
    };
    let both = [&b"Photoshop 3.0\0"[..], &resources()].concat();
    // Longer than one segment, as some programs write it.
    let (first, second) = both.split_at(50);
    let second = [&b"Photoshop 3.0\0"[..], second].concat();
    for (at, part) in [first.to_vec(), second].into_iter().enumerate() {
        let part = JpegSegment::new_with_contents(APP13, part.into());
        worded.segments_mut().insert(at, part);
    }
    let worded = worded.encoder().bytes().to_vec();
    let paired = [jpeg(), with_gps(jpeg())].concat();
    // The details stand in the second directory, which the first names.
    let mut nested = fixture::exif(1);
    let first = nested.len() as u32;
    nested[4..8].copy_from_slice(&first.to_le_bytes());
    nested.extend([1, 0, 0x4a, 1, 4, 0, 1, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0]);
    let hex = |name: &str, data: &[u8]| {
        let digits: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("\n{name}\n{:8}\n{digits}\n", data.len()).into_bytes()
    };
    let old_png = |kind, name: &str, data: &[u8]| {
        let Some(DynImage::Png(mut png)) = crate::xmp::open(png()) else {
            panic!("not a PNG")
        };
        let keyword = format!("Raw profile type {name}");
        let text = crate::xmp::png_text_contents(kind, &keyword, &hex(name, data));
        let title = PngChunk::new(*b"tEXt", Bytes::from_static(b"Title\0a scan"));
        png.chunks_mut().insert(1, PngChunk::new(kind, text.into()));
        png.chunks_mut().insert(1, title);
        png.encoder().bytes().to_vec()
    };
    let block = [&b"Exif\0\0"[..], &fixture::exif(1)].concat();
    for (name, file) in [
        ("words", worded),
        ("pair", paired),
        ("nested", nested),
        ("text", old_png(*b"tEXt", "exif", &block)),
        ("packed", old_png(*b"zTXt", "iptc", &resources())),
    ] {
        assert_eq!(read(&file).unsure, Some(Unsure::Place), "{name}");
        let cleaned = remove_location(file.clone()).expect(name);
        let details = read(&cleaned);
        assert_eq!((details.location, details.unsure), (None, None), "{name}");
        assert_eq!(remove_location(cleaned.clone()).unwrap(), cleaned, "{name}");
        let latitude: Vec<u8> = fixture::LATITUDE
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        for gone in [
            &b"Paris"[..],
            b"Peru",
            b"GPS",
            &latitude,
            &hex("", &latitude)[11..],
        ] {
            assert!(!holds(&cleaned, gone), "{name}");
        }
        for kept in [&b"At dusk"[..], b"Beach", b"prevcam", b"Title\0a scan"] {
            assert_eq!(holds(&cleaned, kept), holds(&file, kept), "{name}");
        }
        if name != "packed" {
            assert_eq!(cleaned.len(), file.len(), "{name}");
        }
    }
}

#[test]
fn photo_details_that_cannot_be_cleared_are_not_called_clear() {
    use img_parts::jpeg::{JpegSegment, markers::APP13};
    let Some(DynImage::Jpeg(mut damaged)) = crate::xmp::open(jpeg()) else {
        panic!("not a JPEG")
    };
    let mut cut = [&b"Photoshop 3.0\0"[..], &resources()].concat();
    cut.truncate(cut.len() - 4);
    damaged
        .segments_mut()
        .insert(0, JpegSegment::new_with_contents(APP13, cut.into()));
    let film = [
        &jpeg()[..],
        b"\0\0\0\x1e\xa9xyz\0\x12\x15\xc7+48.8584+002.2945/",
    ]
    .concat();
    for file in [damaged.encoder().bytes().to_vec(), film] {
        assert!(remove_location(file).is_err());
    }
}

/// Bytes at the end of an iPhone photo, in a box readers pass over.
fn with_more(mut photo: Vec<u8>, more: &[u8]) -> Vec<u8> {
    photo.extend((more.len() as u32 + 8).to_be_bytes());
    photo.extend(b"free");
    photo.extend(more);
    photo
}

#[test]
fn an_iphone_photo_whose_notes_cannot_be_read_is_not_called_clear() {
    let mut photo = heic_with_gps();
    let notes = crate::exif_read::photo(&photo).unwrap().unwrap();
    let at = photo.windows(notes.buf().len());
    let at = at.clone().position(|part| part == notes.buf()).unwrap();
    photo[at..at + 2].copy_from_slice(b"XX");
    assert!(crate::exif_read::photo(&photo).is_err());
    assert!(remove_location(photo).is_err());

    // One without any notes is an ordinary photo.
    let frame = crate::decode::decode(&heic_with_gps(), crate::ImageFormat::Heif).unwrap();
    let plain = crate::apple::encode_heic(&frame.frames[0], None).unwrap();
    assert_eq!(remove_location(plain.clone()).unwrap(), plain);
}

#[test]
fn a_second_copy_of_an_iphone_photos_notes_is_cleared_too() {
    let photo = heic_with_gps();
    let notes = crate::exif_read::photo(&photo).unwrap().unwrap();
    let cleaned = remove_location(with_more(photo, notes.buf())).unwrap();
    assert!(!holds(&cleaned, notes.buf()));
    let mut clear = notes.buf().to_vec();
    crate::exif_edit::remove_gps(&mut clear).unwrap();
    assert_eq!(
        cleaned.windows(clear.len()).filter(|p| *p == clear).count(),
        2
    );
}

#[test]
fn a_packet_under_any_name_is_cleared_in_an_iphone_photo() {
    let words = "xmlns:p='http://ns.adobe.com/photoshop/1.0/' p:City='Paris' p:Headline='Beach'";
    let inside = format!("<r:Description {words}/>");
    let bare = format!("<r:RDF xmlns:r='{RDF}'>{inside}</r:RDF>");
    let named = format!("<xmp:xmpmeta xmlns:xmp='adobe:ns:meta/'>{bare}</xmp:xmpmeta>");
    // An opening that never ends must not hide what follows it.
    let photo = with_more(heic_with_gps(), b"<x:xmpmeta <rdf:RDF ");
    let photo = with_more(with_more(photo, bare.as_bytes()), named.as_bytes());
    let cleaned = remove_location(photo.clone()).unwrap();
    assert_eq!(cleaned.len(), photo.len());
    assert!(!holds(&cleaned, b"Paris") && holds(&cleaned, b"Beach"));
}

#[test]
fn a_place_photographed_or_named_in_words_is_a_place() {
    let entry = |at: usize| 58 + 2 + at * 12;
    let mut facing = fixture::exif(1);
    for (at, tag) in [19u16, 20, 21, 22].into_iter().enumerate() {
        facing[entry(at)..entry(at) + 2].copy_from_slice(&tag.to_le_bytes());
    }
    let mut words = facing.clone();
    // Only the name of the area is left: 24 bytes, of which 8 say how.
    let values = words.len() - 48;
    words[values..].fill(0);
    words[values..values + 13].copy_from_slice(b"ASCII\0\0\0Paris");
    words[entry(1)..entry(1) + 8].copy_from_slice(&[28, 0, 7, 0, 24, 0, 0, 0]);
    let mut empty = words.clone();
    empty[values + 8..values + 24].fill(b' ');
    for (block, place) in [(facing, true), (words, true), (empty, false)] {
        let file = with_block(jpeg(), block);
        let details = read(&file);
        assert_eq!(details.location, None);
        assert_eq!(details.unsure, place.then_some(Unsure::Place));
        let cleaned = read(&remove_location(file).unwrap());
        assert_eq!((cleaned.location, cleaned.unsure), (None, None));
    }
}

#[test]
fn every_copy_of_a_deleted_caption_goes() {
    // Two captions and a make in one directory.
    let mut block = b"II*\0\x08\0\0\0\x03\0".to_vec();
    for (tag, length, at) in [
        (0x010e_u16, 8_u32, 50_u32),
        (0x010e, 8, 58),
        (0x010f, 8, 66),
    ] {
        block.extend(tag.to_le_bytes());
        block.extend(2u16.to_le_bytes());
        block.extend(length.to_le_bytes());
        block.extend(at.to_le_bytes());
    }
    block.extend([0; 4]);
    block.extend(b"Student\0Student\0prevcam\0");
    let file = with_block(jpeg(), block);
    let emptied = set_description_and_keywords(file, None, &[]).unwrap();
    assert!(!holds(&emptied, b"Student"));
    assert_eq!(read(&emptied).description, None);
    assert_eq!(
        camera(&read(&emptied)),
        Some(&Value::Text("prevcam".into()))
    );
}

#[test]
fn a_caption_with_characters_no_photo_can_hold_is_saved_without_them() {
    for file in [
        jpeg(),
        crate::xmp::embed(jpeg(), place_packet("", "").as_bytes()),
    ] {
        let keywords = ["la\u{0}b".to_owned()];
        let words = "Beach\u{b} at\ndusk\u{c}\u{ffff}";
        let saved = set_description_and_keywords(file, Some(words), &keywords).unwrap();
        let details = read(&saved);
        assert_eq!(details.description.as_deref(), Some("Beach at\ndusk"));
        assert_eq!(details.keywords, ["lab"]);
    }
}
