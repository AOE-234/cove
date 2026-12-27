use super::*;
use crate::decode::Frame;
use crate::encode::{SaveFormat, encode};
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
