//! Exporting pages as images, and the choices the export dialog offers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::i18n::Describe;
use prev_image::decode::Frame;
use prev_image::encode::{self, SaveFormat};
use prev_pdf::engine::{Bitmap, PageDisplay, page_pixels};
use prev_pdf::geometry::PixelRect;
use prev_store::atomic;

/// What the export dialog writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Png,
    Jpeg,
    Tiff,
    WebP,
}

impl Format {
    pub const ALL: [Format; 5] = [
        Format::Pdf,
        Format::Png,
        Format::Jpeg,
        Format::Tiff,
        Format::WebP,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Tiff => "TIFF",
            Format::WebP => "WebP",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Tiff => "tiff",
            Format::WebP => "webp",
        }
    }

    /// Whether every page goes into one file.
    pub fn is_multipage(self) -> bool {
        matches!(self, Format::Pdf | Format::Tiff)
    }

    fn save_format(self, quality: u8) -> SaveFormat {
        match self {
            Format::Jpeg => SaveFormat::Jpeg { quality },
            Format::WebP => SaveFormat::WebP,
            Format::Tiff => SaveFormat::Tiff,
            Format::Pdf | Format::Png => SaveFormat::Png,
        }
    }
}

pub const RESOLUTIONS: [f32; 4] = [72.0, 150.0, 300.0, 600.0];
/// JPEG quality choices as (label, quality).
pub fn qualities() -> [(String, u8); 4] {
    [
        (crate::fl!("pages-export-quality-low"), 50),
        (crate::fl!("pages-export-quality-medium"), 75),
        (crate::fl!("pages-export-quality-high"), 92),
        (crate::fl!("pages-export-quality-best"), 98),
    ]
}

/// The file for page `index` of `count` when each page gets its own:
/// "name.png" becomes "name-3.png".
pub fn page_path(target: &Path, index: usize, count: usize) -> PathBuf {
    if count <= 1 {
        return target.to_owned();
    }
    let stem = target
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let digits = count.to_string().len();
    let name = match target.extension() {
        Some(extension) => format!(
            "{stem}-{:0digits$}.{}",
            index + 1,
            extension.to_string_lossy()
        ),
        None => format!("{stem}-{:0digits$}", index + 1),
    };
    target.with_file_name(name)
}

fn render(display: &Arc<dyn PageDisplay>, dpi: f32) -> Result<Bitmap, String> {
    let scale = dpi / 72.0;
    let (width, height) = page_pixels(display.size(), scale);
    let bitmap = display
        .render(
            scale,
            PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        )
        .map_err(|error| error.describe())?;
    if bitmap.width == 0 || bitmap.height == 0 {
        return Err("A page came out empty.".into());
    }
    Ok(bitmap)
}

fn rgb(bitmap: &Bitmap) -> Vec<u8> {
    let (pixels, _) = bitmap.pixels.as_chunks::<4>();
    pixels
        .iter()
        .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
        .collect()
}

/// The most memory the pixels of pages drawn side by side may take.
const PIXELS_AT_ONCE: usize = 1 << 30;
/// The most that a page written as a picture of its own may take.
const LARGEST_PAGE: usize = 1 << 30;

fn page_bytes(page: &Arc<dyn PageDisplay>, dpi: f32) -> usize {
    let (width, height) = page_pixels(page.size(), dpi / 72.0);
    (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4)
}

/// Whether `page` is too large for a picture of this `format` at `dpi`.
pub fn too_large(page: &Arc<dyn PageDisplay>, format: Format, dpi: f32) -> bool {
    let (width, height) = page_pixels(page.size(), dpi / 72.0);
    let longest = match format {
        Format::WebP => 16_384,
        Format::Jpeg => 65_535,
        _ => u32::MAX,
    };
    width.max(height) > longest || (format != Format::Tiff && page_bytes(page, dpi) > LARGEST_PAGE)
}

fn threads_per_page(pages: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    (cores / pages).max(1)
}

/// Draws and packs pages side by side on all but one core, and hands each to
/// `take` in page order. Large pages go fewer at a time, to spare memory, and
/// `pack` gets the threads that this leaves for each, then the page's place.
/// Stops after the first group with a page that failed.
fn each_page<T: Send>(
    pages: &[Arc<dyn PageDisplay>],
    dpi: f32,
    pack: impl Fn(usize, usize, Bitmap) -> Result<T, String> + Sync,
    mut take: impl FnMut(T) -> Result<(), String>,
) -> Result<(), String> {
    let largest = pages.iter().map(|page| page_bytes(page, dpi));
    let fit = PIXELS_AT_ONCE / largest.max().unwrap_or(1).max(1);
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get() - 1);
    let together = fit.clamp(1, cores.max(1));
    for (group, pages) in pages.chunks(together).enumerate() {
        let threads = threads_per_page(pages.len());
        let packed: Vec<_> = std::thread::scope(|scope| {
            let pack = &pack;
            let packing: Vec<_> = pages
                .iter()
                .enumerate()
                .map(|(at, page)| {
                    scope.spawn(move || pack(threads, group * together + at, render(page, dpi)?))
                })
                .collect();
            packing.into_iter().map(|page| page.join()).collect()
        });
        for page in packed {
            take(page.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?)?;
        }
    }
    Ok(())
}

/// One TIFF with a page per image, LZW compressed.
fn write_tiff(
    target: &atomic::ExportTarget,
    pages: &[Arc<dyn PageDisplay>],
    dpi: f32,
) -> Result<(), String> {
    use tiff::encoder::compression::{CompressionAlgorithm, Lzw};
    use tiff::encoder::{Rational, TiffEncoder};
    use tiff::tags::{
        CompressionMethod, PhotometricInterpretation, Predictor, ResolutionUnit, SampleFormat, Tag,
    };
    /// A page compressed in strips of whole rows, each by itself.
    struct Page {
        width: u32,
        height: u32,
        rows: u32,
        strips: Vec<Vec<u8>>,
    }
    let compress = |threads: usize, _, bitmap: Bitmap| {
        let row = bitmap.width as usize * 3;
        let rows = 1_000_000_usize.div_ceil(row);
        let pixels = rgb(&bitmap);
        let strips = pixels.len().div_ceil(rows * row);
        let each = strips.div_ceil(threads);
        let pack = |strips: &[u8]| {
            let strips = strips.chunks(rows * row).map(|strip| {
                let mut bytes = Vec::new();
                Lzw.write_to(&mut bytes, strip).map(|_| bytes)
            });
            strips.collect::<Result<Vec<_>, _>>()
        };
        let packed: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = pixels
                .chunks(each * rows * row)
                .map(|strips| scope.spawn(move || pack(strips)))
                .collect();
            jobs.into_iter().map(|job| job.join()).collect()
        });
        let mut strips = Vec::with_capacity(strips);
        for part in packed {
            let part = part.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            strips.extend(part.map_err(|error| error.to_string())?);
        }
        Ok(Page {
            width: bitmap.width,
            height: bitmap.height,
            rows: rows as u32,
            strips,
        })
    };
    let mut bytes = std::io::Cursor::new(Vec::new());
    let mut encoder = TiffEncoder::new(&mut bytes).map_err(|error| error.to_string())?;
    let mut write = |page: Page| -> tiff::TiffResult<()> {
        let mut image = encoder.image_directory()?;
        let (mut offsets, mut sizes) = (Vec::new(), Vec::new());
        for strip in &page.strips {
            offsets.push(u32::try_from(image.write_data(strip.as_slice())?)?);
            sizes.push(u32::try_from(strip.len())?);
        }
        let resolution = || Rational {
            n: dpi.round() as u32,
            d: 1,
        };
        image.write_tag(Tag::ImageWidth, page.width)?;
        image.write_tag(Tag::ImageLength, page.height)?;
        image.write_tag(Tag::BitsPerSample, &[8_u16; 3][..])?;
        image.write_tag(Tag::SampleFormat, &[SampleFormat::Uint.to_u16(); 3][..])?;
        image.write_tag(Tag::Compression, CompressionMethod::LZW.to_u16())?;
        image.write_tag(Tag::Predictor, Predictor::None.to_u16())?;
        image.write_tag(
            Tag::PhotometricInterpretation,
            PhotometricInterpretation::RGB.to_u16(),
        )?;
        image.write_tag(Tag::StripOffsets, &offsets[..])?;
        image.write_tag(Tag::SamplesPerPixel, 3_u16)?;
        image.write_tag(Tag::RowsPerStrip, page.rows)?;
        image.write_tag(Tag::StripByteCounts, &sizes[..])?;
        image.write_tag(Tag::XResolution, resolution())?;
        image.write_tag(Tag::YResolution, resolution())?;
        image.write_tag(Tag::ResolutionUnit, ResolutionUnit::Inch.to_u16())?;
        image.finish()
    };
    each_page(pages, dpi, compress, |page| {
        write(page).map_err(|error| error.to_string())
    })?;
    target
        .write(bytes.get_ref())
        .map_err(|error| error.to_string())
}

/// Renders `pages` at `dpi` and writes them to `target`: one TIFF, or a
/// file per page for other formats. Returns the files written.
pub fn write_images(
    target: &atomic::ExportTarget,
    pages: &[Arc<dyn PageDisplay>],
    format: Format,
    dpi: f32,
    quality: u8,
) -> Result<Vec<PathBuf>, String> {
    if format == Format::Tiff {
        write_tiff(target, pages, dpi)?;
        return Ok(vec![target.to_path_buf()]);
    }
    let paths: Vec<_> = (0..pages.len())
        .map(|i| page_path(target, i, pages.len()))
        .collect();
    if paths.len() > 1 {
        // Numbered destinations are never replaceable, even through an
        // alias of the open PDF. The write below also requires a new file.
        for path in &paths {
            match path.symlink_metadata() {
                Ok(_) => {
                    return Err(format!(
                        "{} already exists. Choose a different name.",
                        path.display()
                    ));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
    }
    let made = std::sync::Mutex::new(Vec::new());
    let write = |threads: usize, page: usize, bitmap: Bitmap| {
        let frame = Frame {
            width: bitmap.width,
            height: bitmap.height,
            pixels: bitmap.pixels,
            delay: std::time::Duration::ZERO,
        };
        let bytes = encode::encode_page(&frame, format.save_format(quality), threads)
            .map_err(|error| error.describe())?;
        if paths.len() == 1 {
            return target.write(&bytes).map_err(|error| error.to_string());
        }
        let path = &paths[page];
        let file = write_picture(path, &bytes, &frame, format)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        made.lock().unwrap().push((path, file));
        Ok(())
    };
    let written = each_page(pages, dpi, write, Ok);
    if written.is_err() {
        // Pages after the one that failed may be written by now too.
        for (path, file) in made.lock().unwrap().iter() {
            let _ = atomic::take_back(path, file);
        }
    }
    if paths.len() > 1 {
        atomic::sync_parent(target);
    }
    written?;
    Ok(paths)
}

fn write_picture(
    path: &Path,
    bytes: &[u8],
    frame: &Frame,
    format: Format,
) -> std::io::Result<atomic::FileIdentity> {
    atomic::write_one_of_several(path, bytes, |staged| {
        let kind = match format {
            Format::Jpeg => image::ImageFormat::Jpeg,
            Format::WebP => image::ImageFormat::WebP,
            _ => image::ImageFormat::Png,
        };
        // Cove's own bytes, of a size it chose: the library's limit is for others.
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(staged), kind);
        reader.no_limits();
        let picture = reader.decode().map_err(std::io::Error::other)?;
        if (picture.width(), picture.height()) != (frame.width, frame.height) {
            return Err(std::io::Error::other(
                "The exported page has the wrong dimensions.",
            ));
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_page_picture_is_never_published() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan-2.png");
        let frame = Frame {
            width: 4,
            height: 4,
            pixels: vec![255; 64],
            delay: std::time::Duration::ZERO,
        };
        let mut bytes = encode::encode_page(&frame, SaveFormat::Png, 1).unwrap();
        bytes.truncate(bytes.len() / 2);
        assert!(write_picture(&path, &bytes, &frame, Format::Png).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn page_files_are_numbered() {
        let target = Path::new("/tmp/report.png");
        assert_eq!(page_path(target, 0, 1), target);
        assert_eq!(page_path(target, 2, 12), Path::new("/tmp/report-03.png"));
        assert_eq!(page_path(target, 0, 3), Path::new("/tmp/report-1.png"));
    }

    /// 11,600 pixels square, which is 19.3 inches at 600 dpi.
    #[test]
    fn a_large_page_is_published_as_a_picture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("poster.png");
        let side = 11_600;
        let frame = Frame {
            width: side,
            height: side,
            pixels: vec![0; side as usize * side as usize * 4],
            delay: std::time::Duration::ZERO,
        };
        let bytes = encode::encode_page(&frame, SaveFormat::Png, 1).unwrap();
        write_picture(&path, &bytes, &frame, Format::Png).unwrap();
        assert!(path.is_file());
    }

    #[test]
    fn a_page_no_picture_can_hold_is_known_before_it_is_drawn() {
        let page = |width, height| Arc::new(Sized(width, height)) as Arc<dyn PageDisplay>;
        for (page, format, wanted) in [
            (page(612., 792.), Format::Png, false),
            (page(1400., 1400.), Format::Jpeg, false),
            (page(3000., 3000.), Format::Png, true),
            (page(3000., 3000.), Format::Tiff, false),
            (page(2000., 700.), Format::Png, false),
            (page(2000., 700.), Format::WebP, true),
        ] {
            assert_eq!(too_large(&page, format, 600.), wanted, "{format:?}");
        }
    }

    /// A page of this many points that is never drawn.
    struct Sized(f32, f32);

    impl PageDisplay for Sized {
        fn size(&self) -> prev_pdf::geometry::Size {
            prev_pdf::geometry::Size::new(self.0, self.1)
        }
        fn render(&self, _: f32, _: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            unreachable!()
        }
        fn shared_text(&self) -> prev_pdf::engine::Result<Arc<prev_pdf::text::TextLayout>> {
            Ok(Arc::default())
        }
    }

    /// A page that draws this many pixels across, or fails to draw.
    struct Drawn(Option<u32>);

    impl PageDisplay for Drawn {
        fn size(&self) -> prev_pdf::geometry::Size {
            prev_pdf::geometry::Size::new(4., 4.)
        }
        fn render(&self, _: f32, _: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            let width = self
                .0
                .ok_or_else(|| prev_pdf::engine::Error::Engine("damaged".into()))?;
            Ok(Bitmap {
                width,
                height: 4,
                pixels: vec![255; width as usize * 16],
            })
        }
        fn shared_text(&self) -> prev_pdf::engine::Result<Arc<prev_pdf::text::TextLayout>> {
            Ok(Arc::default())
        }
    }

    #[test]
    fn a_page_that_fails_leaves_no_part_of_the_export_behind() {
        let dir = tempfile::tempdir().unwrap();
        let mine = dir.path().join("scan.txt");
        std::fs::write(&mine, "keep").unwrap();
        for bad in [None, Some(0)] {
            for format in [Format::Png, Format::Jpeg, Format::WebP, Format::Tiff] {
                let pages: Vec<Arc<dyn PageDisplay>> = [Some(4), Some(4), bad, Some(4)]
                    .map(|width| Arc::new(Drawn(width)) as _)
                    .into();
                let file = dir.path().join("scan").with_extension(format.extension());
                let target = atomic::ExportTarget::capture(file);
                write_images(&target, &pages, format, 72., 90).unwrap_err();
                let left: Vec<_> = std::fs::read_dir(dir.path())
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .collect();
                assert_eq!(left, [mine.as_path()], "{format:?} {bad:?}");
            }
        }
    }

    struct Letter;

    impl PageDisplay for Letter {
        fn size(&self) -> prev_pdf::geometry::Size {
            prev_pdf::geometry::Size::new(612., 792.)
        }
        fn render(&self, _: f32, _: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            Drawn(Some(1)).render(
                1.,
                PixelRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
            )
        }
        fn shared_text(&self) -> prev_pdf::engine::Result<Arc<prev_pdf::text::TextLayout>> {
            Ok(Arc::default())
        }
    }

    #[test]
    fn large_pages_drawn_a_few_at_a_time_still_use_every_core() {
        let pages: Vec<Arc<dyn PageDisplay>> = (0..20).map(|_| Arc::new(Letter) as _).collect();
        let cores = std::thread::available_parallelism().unwrap().get();
        let mut given = Vec::new();
        let take = |page| {
            given.push(page);
            Ok(())
        };
        each_page(&pages, 600., |threads, page, _| Ok((threads, page)), take).unwrap();
        assert!(given.iter().map(|given| given.1).eq(0..20));
        let together = (cores - 1).clamp(1, 7);
        for group in given.chunks(together) {
            for (threads, page) in group {
                let busy = threads * group.len();
                assert!(busy <= cores.max(group.len()), "page {page}: {threads}");
                assert!(busy + group.len() > cores, "page {page}: {threads}");
            }
        }
    }

    /// Every page has its own width and grey, so one out of place shows.
    #[test]
    fn pages_drawn_side_by_side_come_out_whole_and_in_order() {
        use prev_pdf::engine::Engine;
        use tiff::decoder::{Decoder, DecodingResult};
        use tiff::tags::Tag;
        let count = 2 * std::thread::available_parallelism().unwrap().get() + 3;
        let grey = |page: usize| (page * 250 / count) as u8;
        let displays: Vec<_> = (0..count)
            .map(|page| {
                let bitmap = Bitmap {
                    width: 1,
                    height: 1,
                    pixels: vec![grey(page), grey(page), grey(page), 255],
                };
                let size = prev_pdf::geometry::Size::new(30. + page as f32, 100.);
                let page = prev_pdf::image_page_document(&bitmap, size).unwrap();
                let document = prev_pdf::mupdf_engine::MupdfEngine
                    .open_bytes(&page)
                    .unwrap();
                document.display(0).unwrap()
            })
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let export = |name: &str, format| {
            let target = prev_store::atomic::ExportTarget::capture(dir.path().join(name));
            write_images(&target, &displays, format, 144., 90)
        };

        let mut pictures = Vec::new();
        for (page, path) in export("scan.png", Format::Png).unwrap().iter().enumerate() {
            assert_eq!(*path, page_path(&dir.path().join("scan.png"), page, count));
            let picture = image::open(path).unwrap().into_rgb8();
            assert_eq!(picture.dimensions(), (60 + 2 * page as u32, 200));
            let middle = picture.get_pixel(30 + page as u32, 100).0[0];
            assert!(middle.abs_diff(grey(page)) <= 2, "page {page}: {middle}");
            pictures.push(picture);
        }
        let first = page_path(&dir.path().join("scan.png"), 0, count);
        let before = std::fs::read(&first).unwrap();
        assert!(
            export("scan.png", Format::Png)
                .unwrap_err()
                .contains("already exists")
        );
        assert_eq!(std::fs::read(&first).unwrap(), before);

        export("scan.tiff", Format::Tiff).unwrap();
        let file = std::fs::File::open(dir.path().join("scan.tiff")).unwrap();
        let mut scan = Decoder::new(std::io::BufReader::new(file)).unwrap();
        for (page, picture) in pictures.iter().enumerate() {
            assert_eq!(scan.dimensions().unwrap(), picture.dimensions());
            let resolution = scan.get_tag(Tag::XResolution).unwrap();
            assert_eq!(resolution, tiff::decoder::ifd::Value::Rational(144, 1));
            let DecodingResult::U8(pixels) = scan.read_image().unwrap() else {
                panic!("eight bits a colour")
            };
            assert!(pixels == *picture.as_raw(), "page {page}");
            assert_eq!(scan.more_images(), page + 1 < count);
            if scan.more_images() {
                scan.next_image().unwrap();
            }
        }
    }
}
