use super::*;
use crate::svg::{Svg, xml::document};
use usvg::{Limits, Most, Node, Paint};

fn drawing(content: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">{content}</svg>"#)
}

fn within(content: &str, most: Most) -> (Result<Tree, DecodeError>, [u64; 4]) {
    let xml = drawing(content);
    let limits = Limits::new(most);
    let options = Options {
        image_href_resolver: embedded_only(),
        limits: limits.clone(),
        ..Options::default()
    };
    let tree = read(&document(&xml).unwrap(), &options);
    (tree, limits.used())
}

#[test]
fn layers_alive_together_are_counted() {
    let content = format!(
        "{}<rect width='100' height='100' fill='red'/>{}",
        "<g opacity='.5'>".repeat(5),
        "</g>".repeat(5)
    );
    let tree = within(&content, Most::default()).0.unwrap();
    let drawn = |pictures: u64, live: &dyn Fn() -> bool| {
        let mut pixmap = tiny_skia::Pixmap::new(100, 100).unwrap();
        let whole = 4 * 104 * 104;
        let place = tiny_skia::Transform::identity();
        draw(&tree, place, &mut pixmap, pictures * whole, live)
    };
    assert_eq!(drawn(5, &|| true), Ok(()));
    assert_eq!(drawn(3, &|| true), Err(too_large()));
    assert!(matches!(drawn(5, &|| false), Err(DecodeError::Invalid(_))));
}

const SHADOWED: &str = r##"<filter id="f" x="0" y="0" width="100" height="100" filterUnits="userSpaceOnUse">
    <feFlood flood-opacity="0" result="none"/><feBlend in="SourceGraphic" in2="none" result="shape"/>
    <feColorMatrix in="SourceAlpha" values="0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 127 0" result="hard"/>
    <feOffset dx="3" dy="4"/><feGaussianBlur stdDeviation="2"/>
    <feComposite in2="hard" operator="arithmetic" k2="-1" k3="1"/>
    <feColorMatrix values="0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 .5 0"/><feBlend in2="shape"/></filter>
    <g filter="url(#f)"><rect x="10" y="10" width="80" height="80" rx="9" fill="#39f"/></g>"##;

const CLOUDS: &str = r##"<filter id="f" x="0" y="0" width="1" height="1"><feTurbulence baseFrequency=".04" numOctaves="3"/></filter>
    <rect width="100" height="100" filter="url(#f)"/>"##;

/// The layer of a small tile ends where the filter's area goes on.
#[test]
fn a_filter_looks_the_same_in_a_tile() {
    for content in [SHADOWED, CLOUDS] {
        let svg = Svg::parse(drawing(content).as_bytes()).unwrap();
        let full = svg.render(16.).unwrap();
        for (x, y) in [(100, 100), (700, 700), (1300, 900)] {
            let tile = svg.render_region(16., x, y, 160, 120).unwrap();
            for row in 0..120 {
                let start = ((y as usize + row) * full.width as usize + x as usize) * 4;
                let expected = &full.pixels[start..start + 640];
                let drawn = &tile.pixels[row * 640..][..640];
                assert!(expected == drawn, "tile {x}, {y}, row {row}");
            }
        }
    }
}

#[test]
fn a_spot_light_shines_on_its_place_after_another_filter() {
    let lit = |filters: &str| {
        let content = format!(
            r##"<filter id="a" x="0" y="0" width="100" height="100" filterUnits="userSpaceOnUse"><feOffset/></filter>
            <filter id="b" x="10" y="50" width="80" height="40" filterUnits="userSpaceOnUse">
            <feDiffuseLighting><feSpotLight x="50" y="60" z="20" pointsAtX="50" pointsAtY="70" limitingConeAngle="20"/></feDiffuseLighting></filter>
            <rect width="100" height="100" filter="{filters}"/>"##
        );
        let svg = Svg::parse(drawing(&content).as_bytes()).unwrap();
        svg.render(1.).unwrap().pixels
    };
    let alone = lit("url(#b)");
    let bright = |y: usize| alone[(y * 100 + 50) * 4];
    assert!(bright(68) > 100 && bright(88) == 0);
    assert!(alone == lit("url(#a) url(#b)"));
}

#[test]
fn a_displacement_moves_dots_as_far_as_it_says() {
    let content = r##"<filter id="f" x="0" y="0" width="100" height="100" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">
        <feFlood flood-color="#ff8080" result="map"/>
        <feDisplacementMap in="SourceGraphic" in2="map" scale="20" xChannelSelector="R" yChannelSelector="G"/></filter>
        <g filter="url(#f)"><rect x="40" y="40" width="20" height="20" fill="red"/></g>"##;
    let svg = Svg::parse(drawing(content).as_bytes()).unwrap();
    let frame = svg.render(1.).unwrap();
    let red = |x: usize| frame.pixels[(50 * 100 + x) * 4 + 3] == 255;
    assert_eq!(
        (red(29), red(31), red(49), red(51)),
        (false, true, true, false)
    );
}

fn percent(data: &[u8]) -> String {
    data.iter().map(|byte| format!("%{byte:02X}")).collect()
}

fn holding(kind: &str, data: &[u8]) -> crate::decode::Frame {
    let content = format!(
        r#"<image width="100" height="100" href="data:{kind},{}"/>"#,
        percent(data)
    );
    let svg = Svg::parse(drawing(&content).as_bytes()).unwrap();
    svg.render(1.).unwrap()
}

#[test]
fn a_drawing_inside_a_drawing_is_read_as_carefully() {
    let red = |frame: &crate::decode::Frame| frame.pixels[..4] == [255, 0, 0, 255];
    let square = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="red"/></svg>"#;
    let standard = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#;
    let two = r#"<!DOCTYPE svg [<!ENTITY a "x"><!ENTITY b "&a;">]>"#;
    for kind in ["image/svg+xml", "text/plain"] {
        assert!(red(&holding(kind, square.as_bytes())), "{kind}");
        let named = format!("{standard}{square}");
        assert!(red(&holding(kind, named.as_bytes())), "{kind}");
        let hiding = format!("{two}{}", square.replace("<rect", "<text>&b;</text><rect"));
        let frame = holding(kind, hiding.as_bytes());
        assert!(frame.pixels.iter().all(|byte| *byte == 0), "{kind}");
    }
}

#[test]
fn a_picture_inside_a_drawing_is_checked_like_a_photo() {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    let encoded = |format| {
        let square = image::RgbImage::from_pixel(4, 4, image::Rgb([255, 0, 0]));
        let mut out = std::io::Cursor::new(Vec::new());
        square.write_to(&mut out, format).unwrap();
        out.into_inner()
    };
    for (kind, format) in [("png", Png), ("jpeg", Jpeg), ("gif", Gif), ("webp", WebP)] {
        let data = encoded(format);
        for kind in [format!("image/{kind}"), "text/plain".into()] {
            assert!(holding(&kind, &data).pixels[0] > 250, "{kind}");
        }
    }
    let mut stated = encoded(Png);
    stated[16..24].copy_from_slice(&[0, 0, 0x4e, 0x20, 0, 0, 0x4e, 0x20]);
    let frame = holding("image/png", &stated);
    assert!(frame.pixels.iter().all(|byte| *byte == 0));
}

#[test]
fn a_very_thin_drawing_stays_a_small_picture() {
    for (w, h) in [("0.01", "4000000000"), ("4000000000", "0.01")] {
        let xml = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"/>"#);
        let svg = Svg::parse(xml.as_bytes()).unwrap();
        let (w, h) = svg.size();
        let scale = svg.effective_scale(1.);
        let side = |length: f32| f64::from((length * scale).ceil().max(1.));
        assert!(side(w) * side(h) <= 2. * 64. * 1024. * 1024.);
    }
}

#[test]
fn a_photo_fill_keeps_its_pattern() {
    let content = r##"<pattern id="p" width="1" height="1"><rect width="50" height="50" fill="red"/></pattern><rect id="r" width="50" height="50" fill="url(#p)"/>"##;
    let tree = within(content, Most::default()).0.unwrap();
    let Some(Node::Path(path)) = tree.node_by_id("r") else {
        panic!("no shape");
    };
    assert!(matches!(path.fill().unwrap().paint(), Paint::Pattern(_)));
    let svg = Svg::parse(drawing(content).as_bytes()).unwrap();
    let frame = svg.render_region(2000., 40_000, 40_000, 64, 64).unwrap();
    assert!(
        frame
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [255, 0, 0, 255])
    );
}

/// The letters of a line and where each stands, from left to right.
fn letters(attributes: &str, text: &str) -> Vec<(String, f32)> {
    let xml = drawing(&format!(
        r#"<text id="t" y="50" font-size="10" {attributes}>{text}</text>"#
    ));
    let options = Options {
        fontdb: crate::svg::fonts(),
        ..Options::default()
    };
    let tree = read(&document(&xml).unwrap(), &options).unwrap();
    let Some(Node::Text(text)) = tree.node_by_id("t") else {
        panic!("no text");
    };
    let mut letters: Vec<_> = text
        .layouted()
        .iter()
        .flat_map(|span| &span.positioned_glyphs)
        .map(|glyph| (glyph.text.clone(), glyph.transform().tx))
        .collect();
    letters.sort_by(|a, b| a.1.total_cmp(&b.1));
    letters
}

fn words(letters: &[(String, f32)]) -> String {
    letters.iter().map(|(letter, _)| letter.as_str()).collect()
}

#[test]
fn an_emoji_leaves_the_letters_of_its_line_in_their_own_font() {
    for font in ["Helvetica", "Arial", "Times New Roman"] {
        let family = format!(r#"font-family="{font}""#);
        let steps = |text: &str| -> Vec<f32> {
            let line = letters(&family, text);
            let word = &line[line.len() - 4..];
            word.windows(2).map(|pair| pair[1].1 - pair[0].1).collect()
        };
        for (line, word) in [("✅ Done", "Done"), ("📊 Data", "Data")] {
            for (with, alone) in steps(line).iter().zip(steps(word)) {
                assert!((with - alone).abs() < 0.01, "{font} {line}");
            }
        }
    }
    let content = r#"<text x="10" y="50" font-size="40">✅</text>"#;
    let svg = Svg::parse(drawing(content).as_bytes()).unwrap();
    let frame = svg.render(1.).unwrap();
    let mut dots = frame.pixels.as_chunks::<4>().0.iter();
    assert!(dots.any(|[r, g, _, a]| *a > 0 && g.saturating_sub(*r) > 40));
}

#[test]
fn hebrew_without_kerning_keeps_its_order() {
    for font in ["Arial", "Times New Roman", "Arial Hebrew"] {
        let family = format!(r#"font-family="{font}""#);
        let kerned = letters(&family, "שלום");
        assert_eq!(words(&kerned), "םולש", "{font}");
        let plain = letters(&format!(r#"{family} font-kerning="none""#), "שלום");
        assert_eq!(words(&plain), "םולש", "{font}");
    }
}

#[test]
fn text_after_a_paragraph_mark_is_drawn() {
    let line = words(&letters(r#"font-family="Arial""#, "ab\u{2029}cd"));
    let (ab, cd) = (line.find("ab").unwrap(), line.find("cd").unwrap());
    assert!(ab < cd);
}
