use crate::decode::DecodeError;
use crate::svg::Svg;
use std::time::{Duration, Instant};

const NAMED: &str = r#"<?xml version="1.0" encoding="utf-8" standalone="no"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN"
  "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
"#;
const SQUARE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="red"/></svg>"#;

fn first_pixel(xml: &str) -> [u8; 4] {
    let frame = Svg::parse(xml.as_bytes()).unwrap().render(1.).unwrap();
    frame.pixels[..4].try_into().unwrap()
}

#[test]
fn a_drawing_that_names_the_standard_opens_and_draws() {
    let red = [255, 0, 0, 255];
    let named = format!("{NAMED}{SQUARE}");
    assert_eq!(first_pixel(&named), red);
    assert_eq!(first_pixel(&format!("<!DOCTYPE svg [ ]>{SQUARE}")), red);

    use std::io::Write;
    let mut zip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    zip.write_all(named.as_bytes()).unwrap();
    let zipped = zip.finish().unwrap();
    assert!(Svg::parse(&zipped).is_ok());
    let data: String = zipped.iter().map(|byte| format!("%{byte:02X}")).collect();
    let holding = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><image width="4" height="4" href="data:image/svg+xml,{data}"/></svg>"#
    );
    assert_eq!(first_pixel(&holding), red);
}

#[test]
fn a_drawing_that_names_the_standard_still_reads_no_other_file() {
    let picture = std::env::temp_dir().join(format!("prev-linked-{}.png", std::process::id()));
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
        .save(&picture)
        .unwrap();
    let xml = format!(
        r#"{NAMED}<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><image width="4" height="4" href="{}"/></svg>"#,
        picture.display()
    );
    let seen = first_pixel(&xml);
    std::fs::remove_file(&picture).unwrap();
    assert_eq!(seen[3], 0);
}

#[test]
fn an_older_illustrator_drawing_opens() {
    let names: String = [
        "extend",
        "ai",
        "graphs",
        "vars",
        "imrep",
        "sfw",
        "custom",
        "adobe_xpath",
    ]
    .iter()
    .map(|name| format!("\t<!ENTITY ns_{name} \"http://ns.adobe.com/{name}/1.0/\">\n"))
    .collect();
    let drawing = format!(
        r##"<?xml version="1.0" encoding="utf-8"?>
<!-- Generator: Adobe Illustrator 13.0.0 -->
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
{names}	<!ENTITY ns_svg "http://www.w3.org/2000/svg">
	<!ENTITY ink '#ff0000'>
]>
<svg xmlns:x="&ns_extend;" xmlns:i="&ns_ai;" xmlns="&ns_svg;" width="4" height="4"><rect width="4" height="4" fill="&ink;"/></svg>"##
    );
    assert_eq!(first_pixel(&drawing), [255, 0, 0, 255]);
}

#[test]
fn entities_that_grow_or_reach_outside_are_refused_at_once() {
    let list = |entities: &str, used: &str| {
        format!(
            r#"<!DOCTYPE svg [{entities}]><svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><text>{used}</text></svg>"#
        )
    };
    let first = r#"<!ENTITY a0 "ha">"#;
    let (mut deep, mut wide) = (first.to_owned(), first.to_owned());
    for n in 1..200 {
        deep += &format!(r#"<!ENTITY a{n} "&a{};">"#, n - 1);
    }
    for n in 1..12 {
        let ten = format!("&a{};", n - 1).repeat(10);
        wide += &format!(r#"<!ENTITY a{n} "{ten}">"#);
    }
    let long = format!(r#"<!ENTITY a "{}">"#, "ha".repeat(500_000));
    let file = r#"<!ENTITY a SYSTEM "file:///etc/hosts">"#;
    let address = r#"<!ENTITY a SYSTEM "http://127.0.0.1:9/a">"#;
    let whole_list = r#"<!ENTITY % a SYSTEM "http://127.0.0.1:9/a"> %a;"#;
    let start = Instant::now();
    for (name, drawing) in [
        ("deep", list(&deep, "&a199;")),
        ("wide", list(&wide, "&a11;")),
        ("one long, used often", list(&long, &"&a;".repeat(300_000))),
        ("tags", list(r#"<!ENTITY a "<g/>">"#, "&a;")),
        ("cut short", list(r#"<!ENTITY a "ha"#, "&a;")),
        ("file", list(file, "&a;")),
        ("address", list(address, "&a;")),
        ("whole list", list(whole_list, "")),
    ] {
        let answer = Svg::parse(drawing.as_bytes());
        assert!(matches!(answer, Err(DecodeError::Invalid(_))), "{name}");
    }
    assert!(start.elapsed() < Duration::from_secs(5));
}
