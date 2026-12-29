#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! Made-up test files, so no real document or photo is ever measured:
//! text PDFs, "scanned" PDFs whose pages are
//! full-page JPEGs at 300 dpi, a PDF with a form field, and phone-sized
//! photos as JPEG and HEIC (the HEICs made by macOS's own encoder).

use std::fmt::Write as _;
use std::path::Path;

/// Letter size, in points.
const PAGE: (f32, f32) = (612.0, 792.0);
/// A letter page scanned at 300 dpi.
const SCAN: (u32, u32) = (2550, 3300);

/// The photo sizes measured: 12, 24 and 48 megapixels.
pub const PHOTOS: [(&str, u32, u32); 3] = [
    ("12mp", 4032, 3024),
    ("24mp", 6000, 4000),
    ("48mp", 8064, 6048),
];

/// A small, repeatable random number source.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// Builds a PDF one object at a time.
#[derive(Default)]
struct Pdf {
    objects: Vec<Option<Vec<u8>>>,
}

impl Pdf {
    fn reserve(&mut self) -> usize {
        self.objects.push(None);
        self.objects.len()
    }

    fn set(&mut self, id: usize, body: impl Into<Vec<u8>>) {
        self.objects[id - 1] = Some(body.into());
    }

    fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        let id = self.reserve();
        self.set(id, body);
        id
    }

    fn stream(&mut self, dictionary: &str, data: &[u8]) -> usize {
        let mut body = format!("<< {dictionary} /Length {} >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.add(body)
    }

    fn finish(self, root: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(object.as_deref().expect("every object set"));
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
        for offset in offsets {
            let _ = writeln!(table, "{offset:010} 00000 n ");
        }
        let _ = write!(
            table,
            "trailer\n<< /Size {} /Root {root} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            self.objects.len() + 1
        );
        out.extend_from_slice(table.as_bytes());
        out
    }
}

const WORDS: &[&str] = &[
    "the",
    "student",
    "answer",
    "photosynthesis",
    "energy",
    "cell",
    "because",
    "therefore",
    "results",
    "experiment",
    "membrane",
    "protein",
    "glucose",
    "observed",
    "increase",
    "temperature",
    "hypothesis",
    "data",
    "shows",
    "which",
    "and",
    "of",
    "in",
    "a",
    "to",
    "measured",
    "sample",
    "rate",
    "enzyme",
    "reaction",
    "graph",
    "conclusion",
    "method",
];

/// Sixty lines of 10-point text, as a dense typed page.
fn text_content(page: usize) -> Vec<u8> {
    let mut noise = Noise(0x9e37_79b9 ^ (page as u32 + 1));
    let mut content = String::from("BT /F1 10 Tf 12 TL 54 744 Td\n");
    let _ = writeln!(content, "(Page {} of the packet) Tj T* T*", page + 1);
    for _ in 0..58 {
        let mut line = String::new();
        while line.len() < 96 {
            line.push_str(WORDS[noise.next() as usize % WORDS.len()]);
            line.push(' ');
        }
        let _ = writeln!(content, "({}) Tj T*", line.trim_end());
    }
    content.push_str("ET\n");
    content.into_bytes()
}

/// A page as a phone scanner makes it: off-white paper with grain and
/// blue handwriting, JPEG at quality 80.
fn scan_jpeg(page: usize) -> Vec<u8> {
    let (width, height) = SCAN;
    let mut noise = Noise(0x1234_5678 ^ (page as u32 + 7));
    let image = image::RgbImage::from_fn(width, height, |x, y| {
        let grain = (noise.next() % 9) as i32 - 4;
        let line = y % 96;
        let wave = ((x as f32 / 23.0 + page as f32).sin() * 9.0) as i32;
        let ink = line > 40 && (line as i32 - 60 - wave).abs() < 3 && x > 200 && x < 2350;
        let rule = line == 0;
        let (red, green, blue) = if ink {
            (30, 40, 120)
        } else if rule {
            (170, 190, 215)
        } else {
            (244, 241, 233)
        };
        let shade = |value: i32| (value + grain).clamp(0, 255) as u8;
        image::Rgb([shade(red), shade(green), shade(blue)])
    });
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 80)
        .encode_image(&image)
        .expect("encode a scan");
    bytes
}

/// A drawing: `curves` short curves, which take as long to read as they do in
/// a map.
fn curves(page: usize, curves: usize) -> Vec<u8> {
    let mut noise = Noise(0x51ed_270b ^ (page as u32 + 1));
    let mut content = String::from("0.3 w\n");
    for _ in 0..curves {
        let (x, y) = (noise.next() % 580, noise.next() % 760);
        let _ = writeln!(
            content,
            "{x} {y} m {} {} {} {} {} {} c S",
            x + 5,
            y + 9,
            x + 12,
            y + 3,
            x + 20,
            y + 14
        );
    }
    content.into_bytes()
}

enum Content {
    Text,
    Scan,
    /// Pages already made into pictures of [`SCAN`]'s size.
    Pictures(Vec<Vec<u8>>),
    Curves(usize),
}

/// A PDF of `pages` pages and, with `form`, a text field on the first page.
fn document(pages: usize, content: Content, form: bool) -> Vec<u8> {
    let mut pdf = Pdf::default();
    let catalog = pdf.reserve();
    let tree = pdf.reserve();
    let font = pdf
        .add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let field = form.then(|| pdf.reserve());
    let mut kids = Vec::new();
    for page in 0..pages {
        let id = pdf.reserve();
        let (contents, resources) = match &content {
            Content::Text => (
                pdf.stream("", &text_content(page)),
                format!("<< /Font << /F1 {font} 0 R >> >>"),
            ),
            Content::Curves(count) => (pdf.stream("", &curves(page, *count)), "<< >>".to_owned()),
            Content::Scan | Content::Pictures(_) => {
                let jpeg = match &content {
                    Content::Pictures(pictures) => pictures[page].clone(),
                    _ => scan_jpeg(page),
                };
                let image = pdf.stream(
                    &format!(
                        "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
                        SCAN.0, SCAN.1
                    ),
                    &jpeg,
                );
                let draw = format!("q {} 0 0 {} 0 0 cm /Im0 Do Q\n", PAGE.0, PAGE.1);
                (
                    pdf.stream("", draw.as_bytes()),
                    format!("<< /XObject << /Im0 {image} 0 R >> /Font << /F1 {font} 0 R >> >>"),
                )
            }
        };
        let annots = match (page, field) {
            (0, Some(field)) => format!(" /Annots [{field} 0 R]"),
            _ => String::new(),
        };
        pdf.set(
            id,
            format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 {} {}] /Contents {contents} 0 R /Resources {resources}{annots} >>",
                PAGE.0, PAGE.1
            ),
        );
        kids.push(id);
    }
    let kids_list: Vec<String> = kids.iter().map(|id| format!("{id} 0 R")).collect();
    pdf.set(
        tree,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids_list.join(" "),
            kids.len()
        ),
    );
    let mut extra = String::new();
    if let Some(field) = field {
        pdf.set(
            field,
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V () /Rect [72 640 320 670] /F 4 /P {} 0 R /DA (/Helv 12 Tf 0 g) /MK << /BC [0 0 0] >> >>",
                kids[0]
            ),
        );
        let _ = write!(
            extra,
            " /AcroForm << /Fields [{field} 0 R] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv {font} 0 R >> >> >>"
        );
    }
    pdf.set(
        catalog,
        format!("<< /Type /Catalog /Pages {tree} 0 R{extra} >>"),
    );
    pdf.finish(catalog)
}

pub fn text_pdf(pages: usize) -> Vec<u8> {
    document(pages, Content::Text, false)
}

/// Pages that take about 40 ms each to read.
pub fn heavy_pdf(pages: usize) -> Vec<u8> {
    document(pages, Content::Curves(60_000), false)
}

/// Typed pages as a scanner makes them, so that there are words to recognize.
pub fn typed_scan_pdf(pages: usize) -> Vec<u8> {
    use iced::futures::executor::block_on;
    use prev_pdf::worker::{DocumentHandle, flatten};
    let dir = tempfile::tempdir().expect("a folder for the typed pages");
    let path = dir.path().join("typed.pdf");
    std::fs::write(&path, text_pdf(pages)).expect("write the typed pages");
    let engine = std::sync::Arc::new(prev_pdf::mupdf_engine::MupdfEngine);
    let (handle, opened) = DocumentHandle::open(engine, path);
    flatten(block_on(opened)).expect("open the typed pages");
    let pictures = (0..pages)
        .map(|page| {
            let display = flatten(block_on(handle.display(page))).expect("read the page");
            let (width, height) = SCAN;
            let area = prev_pdf::geometry::PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            };
            let drawn = display
                .render(width as f32 / PAGE.0, area)
                .expect("draw the page");
            let picture =
                image::RgbaImage::from_raw(width, height, drawn.pixels).expect("a whole picture");
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
                .encode_image(&image::DynamicImage::from(picture).to_rgb8())
                .expect("encode the page");
            jpeg
        })
        .collect();
    document(pages, Content::Pictures(pictures), false)
}

pub fn scan_pdf(pages: usize) -> Vec<u8> {
    document(pages, Content::Scan, false)
}

pub fn form_pdf(pages: usize) -> Vec<u8> {
    document(pages, Content::Text, true)
}

/// A photo-like picture: soft gradients with sensor noise.
fn photo(width: u32, height: u32) -> image::RgbImage {
    let mut noise = Noise(0x2545_f491);
    image::RgbImage::from_fn(width, height, |x, y| {
        let grain = (noise.next() % 13) as i32 - 6;
        let fx = x as f32 / width as f32;
        let fy = y as f32 / height as f32;
        let red = 120.0 + 100.0 * (fx * 6.0).sin() * (1.0 - fy);
        let green = 110.0 + 80.0 * (fy * 5.0 + fx * 2.0).cos();
        let blue = 90.0 + 120.0 * fy;
        let shade = |value: f32| (value as i32 + grain).clamp(0, 255) as u8;
        image::Rgb([shade(red), shade(green), shade(blue)])
    })
}

/// Writes every fixture into `dir`.
pub fn write_all(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("packet-300.pdf"), text_pdf(300))?;
    std::fs::write(dir.join("scans-20.pdf"), scan_pdf(20))?;
    std::fs::write(dir.join("form-3.pdf"), form_pdf(3))?;
    std::fs::write(
        dir.join("scans-form-3.pdf"),
        document(3, Content::Scan, true),
    )?;
    for (name, width, height) in PHOTOS {
        let picture = photo(width, height);
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode_image(&picture)
            .map_err(std::io::Error::other)?;
        std::fs::write(dir.join(format!("photo-{name}.jpg")), jpeg)?;
        let png = dir.join(format!("photo-{name}.png"));
        picture.save(&png).map_err(std::io::Error::other)?;
        let status = std::process::Command::new("/usr/bin/sips")
            .args(["-s", "format", "heic"])
            .arg(&png)
            .arg("--out")
            .arg(dir.join(format!("photo-{name}.heic")))
            .output()?;
        std::fs::remove_file(&png)?;
        if !status.status.success() {
            return Err(std::io::Error::other("sips could not make a HEIC"));
        }
    }
    Ok(())
}

/// Inserts an EXIF block saying `orientation` after a JPEG's start, as a
/// phone does for a photo taken sideways.
fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    tiff.extend_from_slice(&orientation.to_be_bytes());
    tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let mut segment = b"Exif\0\0".to_vec();
    segment.extend_from_slice(&tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xff, 0xe1]);
    out.extend_from_slice(&((segment.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&segment);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn tool(program: &str, args: &[&std::ffi::OsStr]) -> std::io::Result<()> {
    let output = std::process::Command::new(program).args(args).output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )))
    }
}

/// The photos for comparing what editing and exporting write: Display P3
/// photos as an iPhone takes them (HEIC and JPEG), JPEGs turned by EXIF
/// orientation 6 and 8, a HEIC turned by its own rotation, one with
/// transparency and one holding two images; plus plain 12 MP photos.
/// The HEICs come from macOS's encoder (`sips`) and libheif's
/// (`heif-enc`), both on this Mac.
pub fn write_photos(dir: &Path) -> std::io::Result<()> {
    use std::ffi::OsStr;
    std::fs::create_dir_all(dir)?;
    let profile = Path::new("/System/Library/ColorSync/Profiles/Display P3.icc");
    let heif_enc = "/opt/homebrew/bin/heif-enc";
    let picture = photo(4032, 3024);
    let png = dir.join("source.png");
    picture.save(&png).map_err(std::io::Error::other)?;
    tool(
        "/usr/bin/sips",
        &[
            "--embedProfile".as_ref(),
            profile.as_os_str(),
            png.as_os_str(),
        ],
    )?;
    for (format, name) in [("heic", "p3.heic"), ("jpeg", "p3.jpg")] {
        tool(
            "/usr/bin/sips",
            &[
                OsStr::new("-s"),
                OsStr::new("format"),
                OsStr::new(format),
                png.as_os_str(),
                OsStr::new("--out"),
                dir.join(name).as_os_str(),
            ],
        )?;
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode_image(&picture)
        .map_err(std::io::Error::other)?;
    for orientation in [6, 8] {
        std::fs::write(
            dir.join(format!("orientation-{orientation}.jpg")),
            with_orientation(&jpeg, orientation),
        )?;
    }
    std::fs::remove_file(&png)?;
    let small = dir.join("small.png");
    let mut noise = Noise(0x5eed_1234);
    image::RgbaImage::from_fn(1600, 1200, |x, y| {
        let grain = (noise.next() % 9) as u8;
        image::Rgba([
            ((x * 255 / 1600) as u8).saturating_add(grain),
            (y * 255 / 1200) as u8,
            if x < 500 { 220 } else { 40 },
            (64 + x * 191 / 1600) as u8,
        ])
    })
    .save(&small)
    .map_err(std::io::Error::other)?;
    let other = dir.join("other.png");
    image::RgbaImage::from_pixel(800, 600, image::Rgba([20, 160, 60, 255]))
        .save(&other)
        .map_err(std::io::Error::other)?;
    let quality = [OsStr::new("-q"), OsStr::new("92")];
    tool(
        heif_enc,
        &[
            quality[0],
            quality[1],
            small.as_os_str(),
            OsStr::new("-o"),
            dir.join("alpha.heic").as_os_str(),
        ],
    )?;
    tool(
        heif_enc,
        &[
            quality[0],
            quality[1],
            OsStr::new("--no-alpha"),
            small.as_os_str(),
            other.as_os_str(),
            OsStr::new("-o"),
            dir.join("two-images.heic").as_os_str(),
        ],
    )?;
    tool(
        heif_enc,
        &[
            quality[0],
            quality[1],
            OsStr::new("--no-alpha"),
            OsStr::new("--rotate-cw"),
            OsStr::new("90"),
            small.as_os_str(),
            OsStr::new("-o"),
            dir.join("turned.heic").as_os_str(),
        ],
    )?;
    std::fs::remove_file(&small)?;
    std::fs::remove_file(&other)?;
    Ok(())
}

/// Folders of `count` phone photos at each size measured, for timing: the
/// 12, 24 and 48 MP photos copied under new names.
pub fn write_folders(fixtures: &Path, out: &Path) -> std::io::Result<()> {
    for (name, _, _) in PHOTOS {
        for format in ["heic", "jpg"] {
            for count in [1, 10, 40] {
                let folder = out.join(format!("{name}-{format}-{count}"));
                std::fs::create_dir_all(&folder)?;
                for index in 0..count {
                    let target = folder.join(format!("photo-{index:02}.{format}"));
                    if !target.exists() {
                        std::fs::copy(fixtures.join(format!("photo-{name}.{format}")), target)?;
                    }
                }
            }
        }
    }
    Ok(())
}
