//! The same pixel buffers as the original photo and drop samples. Preserve
//! RGB versus RGBA, since these exercise different decoder paths.
use std::path::Path;
const LAKE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="1200">
<defs><linearGradient id="sky" x2="0" y2="1"><stop stop-color="#efae80"/><stop offset="1" stop-color="#f9e4c5"/></linearGradient>
<linearGradient id="lake" x2="0" y2="1"><stop stop-color="#afbeb9"/><stop offset="1" stop-color="#607e80"/></linearGradient></defs>
<rect width="1600" height="665" fill="url(#sky)"/><circle cx="1050" cy="474" r="88" fill="#fff2d7"/>
<path d="M0 550 210 392 368 478 605 282 865 516 1001 444 1211 548 1412 368 1600 484V690H0Z" fill="#919b80"/>
<path d="M0 630 279 477 519 591 761 443 1039 597 1320 492 1600 584V690H0Z" fill="#61705c"/>
<rect y="664" width="1600" height="536" fill="url(#lake)"/><rect y="656" width="1600" height="20" fill="#cfd0bf"/>
<ellipse cx="1050" cy="730" rx="160" ry="24" fill="#cbd1c2"/><path d="M112 1070q235-62 480 0" fill="none" stroke="#597271" stroke-width="24" stroke-linecap="round"/>
</svg>"##;

pub struct ImageFixture;

impl ImageFixture {
    pub fn rgb(path: impl AsRef<Path>, width: u32, height: u32, color: [u8; 3]) {
        image::RgbImage::from_pixel(width, height, image::Rgb(color))
            .save(path)
            .unwrap();
    }

    pub fn rgba(path: impl AsRef<Path>, width: u32, height: u32, color: [u8; 4]) {
        image::RgbaImage::from_pixel(width, height, image::Rgba(color))
            .save(path)
            .unwrap();
    }

    pub fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(width, height, image::Rgba(color))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    pub fn svg(white: bool) -> String {
        let (coral, brown) = if white {
            ("#fff", "#fff")
        } else {
            ("#b8573b", "#3d342e")
        };
        let attrs = if white {
            "viewBox='0 0 512 512'"
        } else {
            "width='512' height='512'"
        };
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' {attrs}><circle cx='256' cy='256' r='166' fill='none' stroke='{coral}' stroke-width='28'/><path fill='{coral}' d='M256 116q-82 66 0 136 82-70 0-136Z'/><path d='M143 287q54-53 113 0t113 0' fill='none' stroke='{brown}' stroke-width='23' stroke-linecap='round'/></svg>"
        )
    }

    pub fn lake(path: &Path) {
        let frame = prev_image::svg::Svg::parse_isolated(LAKE)
            .unwrap()
            .render(1.)
            .unwrap();
        let rgba = ::image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels).unwrap();
        if path.extension().is_some_and(|ext| ext == "jpg") {
            ::image::DynamicImage::ImageRgba8(rgba)
                .into_rgb8()
                .save(path)
                .unwrap();
        } else {
            rgba.save(path).unwrap();
        }
    }
}
