//! Pure-Rust combining of PDFs and images into a single validated PDF.
//!
//! Used both by `File → Combine Files…` (writes a brand-new PDF, refusing to
//! overwrite any input file) and by multi-file `Insert Pages` / drag-and-drop
//! `Add to This PDF` (combines all inputs off-thread into one validated PDF so
//! the insertion into an open document commits as one atomic, single-Undo step).

use std::path::{Path, PathBuf};

use prev_pdf::engine::{Document, Engine};
use prev_pdf::geometry::Size;
use prev_pdf::mupdf_engine::MupdfEngine;

use crate::filetype::{self, FileKind};

const DEFAULT_PAGE_SIZE: Size = Size::new(612.0, 792.0); // US Letter

/// One entry listed in the Combine Files sheet.
#[derive(Debug, Clone)]
pub struct CombineEntry {
    pub path: PathBuf,
    pub name: String,
    pub pages: EntryKind,
    pub size_bytes: u64,
    /// File identity recorded when this entry was listed, so an external
    /// replacement on disk before Save is caught and refused.
    pub identity: Option<prev_store::atomic::FileIdentity>,
}

/// One input fed to [`combine_sources`]: either a verified disk file or a live
/// in-memory PDF snapshot (including unsaved grades/form entries from an open tab).
#[derive(Debug, Clone)]
pub enum CombineSource {
    File {
        path: PathBuf,
        expected_identity: Option<prev_store::atomic::FileIdentity>,
    },
    Memory {
        name: String,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    Pdf { pages: usize },
    Image,
    Svg,
    LockedPdf,
    Unreadable(String),
}

impl EntryKind {
    pub fn is_combinable(&self) -> bool {
        matches!(self, Self::Pdf { .. } | Self::Image | Self::Svg)
    }

    pub fn page_count(&self) -> usize {
        match self {
            Self::Pdf { pages } => *pages,
            Self::Image | Self::Svg => 1,
            Self::LockedPdf | Self::Unreadable(_) => 0,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Pdf { pages: 1 } => "1 page".to_owned(),
            Self::Pdf { pages } => format!("{pages} pages"),
            Self::Image => "1 image".to_owned(),
            Self::Svg => "1 vector image".to_owned(),
            Self::LockedPdf => "Password-protected (skipped)".to_owned(),
            Self::Unreadable(reason) => format!("Unreadable ({reason})"),
        }
    }
}

/// Output of combining multiple files into one validated in-memory PDF.
#[derive(Debug, Clone)]
pub struct CombinedPdf {
    pub bytes: Vec<u8>,
    pub total_pages: usize,
    pub skipped_locked: Vec<String>,
}

/// Probes one path off-thread to determine its type, page count, and file size
/// for the Combine Files list.
pub fn probe_entry(path: PathBuf) -> CombineEntry {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let identity = prev_store::atomic::FileIdentity::of_path(&path).ok();
    let size_bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
    let pages = match filetype::detect_path(&path) {
        Ok(Some(FileKind::Pdf)) => match MupdfEngine.open(&path) {
            Ok(doc) if doc.needs_password() => EntryKind::LockedPdf,
            Ok(doc) => match doc.page_count() {
                Ok(n) if n > 0 => EntryKind::Pdf { pages: n },
                Ok(_) => EntryKind::Unreadable("0 pages".to_owned()),
                Err(err) => EntryKind::Unreadable(err.to_string()),
            },
            Err(err) => EntryKind::Unreadable(err.to_string()),
        },
        Ok(Some(FileKind::Image(prev_image::ImageFormat::Tiff))) => {
            match std::fs::File::open(&path)
                .ok()
                .and_then(prev_image::decode::tiff_page_count)
            {
                Some(1) => EntryKind::Image,
                Some(pages) => EntryKind::Pdf { pages },
                None => EntryKind::Unreadable(crate::fl!("image-tiff-read")),
            }
        }
        Ok(Some(FileKind::Image(_))) => EntryKind::Image,
        Ok(Some(FileKind::Svg)) => EntryKind::Svg,
        Ok(Some(_)) => EntryKind::Unreadable("Not a PDF or image".to_owned()),
        Ok(None) => EntryKind::Unreadable("Unsupported file".to_owned()),
        Err(err) => EntryKind::Unreadable(err.to_string()),
    };
    CombineEntry {
        path,
        name,
        pages,
        size_bytes,
        identity,
    }
}

/// Returns `true` if `target` resolves to the same path or file identity
/// (including symlinks and hard links) as any input in `inputs`.
pub fn overwrites_input(target: &Path, inputs: &[PathBuf]) -> bool {
    let target_canon = prev_store::paths::canonical(target);
    inputs.iter().any(|input| {
        prev_store::paths::canonical(input) == target_canon
            || crate::saving::same_file(target, input)
    })
}

fn read_verified_file(
    path: &Path,
    expected_identity: Option<&prev_store::atomic::FileIdentity>,
) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if let Some(expected) = expected_identity
        && expected.require_at(path).is_err()
    {
        return Err(
            "the file changed on disk since it was added — remove and re-add it to confirm"
                .to_owned(),
        );
    }
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let opened_identity = prev_store::atomic::FileIdentity::from_metadata(
        &file.metadata().map_err(|e| e.to_string())?,
    );
    if let Some(expected) = expected_identity
        && *expected != opened_identity
    {
        return Err(
            "the file changed on disk since it was added — remove and re-add it to confirm"
                .to_owned(),
        );
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if opened_identity.require_at(path).is_err() {
        return Err(
            "the file changed on disk while reading — remove and re-add it to confirm".to_owned(),
        );
    }
    Ok(bytes)
}

/// Turns one [`CombineSource`] into PDF bytes + page count.
/// Returns `Ok(None)` when the file is a password-protected PDF so callers can
/// record and report it without failing the remaining inputs.
fn source_to_pdf_bytes(
    source: &CombineSource,
    image_page_size: Size,
) -> Result<Option<(Vec<u8>, usize)>, String> {
    match source {
        CombineSource::Memory { name, bytes } => {
            let failed = |err: String| format!("{name}: {err}");
            let doc = MupdfEngine
                .open_bytes(bytes)
                .map_err(|e| failed(e.to_string()))?;
            if doc.needs_password() {
                return Ok(None);
            }
            let pages = doc.page_count().map_err(|e| failed(e.to_string()))?;
            if pages == 0 {
                return Err(failed("PDF has no pages".to_owned()));
            }
            Ok(Some((bytes.clone(), pages)))
        }
        CombineSource::File {
            path,
            expected_identity,
        } => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let failed = |err: String| format!("{name}: {err}");
            let bytes = read_verified_file(path, expected_identity.as_ref()).map_err(&failed)?;
            let kind = filetype::detect_path(path)
                .map_err(|e| failed(e.to_string()))?
                .ok_or_else(|| failed("Unsupported file type".to_owned()))?;
            match kind {
                FileKind::Pdf => {
                    let doc = MupdfEngine
                        .open_bytes(&bytes)
                        .map_err(|e| failed(e.to_string()))?;
                    if doc.needs_password() {
                        return Ok(None);
                    }
                    let pages = doc.page_count().map_err(|e| failed(e.to_string()))?;
                    if pages == 0 {
                        return Err(failed("PDF has no pages".to_owned()));
                    }
                    Ok(Some((bytes, pages)))
                }
                FileKind::Image(format @ prev_image::ImageFormat::Tiff)
                    if prev_image::decode::copy_only(&bytes, format)
                        == Some(prev_image::decode::CopyOnly::MultiPage) =>
                {
                    let mut pdf = prev_pdf::PictureDocument::new();
                    let count = prev_image::apple::tiff_pages(bytes, |frame| {
                        pdf.add_fitted(
                            &prev_pdf::engine::Bitmap {
                                width: frame.width,
                                height: frame.height,
                                pixels: frame.pixels,
                            },
                            image_page_size,
                        )
                        .map_err(|e| e.to_string())
                    })
                    .map_err(&failed)?;
                    Ok(Some((
                        pdf.finish().map_err(|e| failed(e.to_string()))?,
                        count,
                    )))
                }
                FileKind::Image(format) => {
                    let bitmap = crate::paste::decode(&bytes, format)
                        .ok_or_else(|| failed("Could not decode image".to_owned()))?;
                    let pdf = prev_pdf::image_page_document(&bitmap, image_page_size)
                        .map_err(|e| failed(e.to_string()))?;
                    Ok(Some((pdf, 1)))
                }
                FileKind::Svg => {
                    let svg = prev_image::svg::Svg::parse(&bytes, path.parent())
                        .map_err(|e| failed(e.to_string()))?;
                    let (w, h) = svg.size();
                    let scale = (2048.0 / w.max(h).max(1.0)).clamp(1.0, 4.0);
                    let frame = svg.render(scale).map_err(|e| failed(e.to_string()))?;
                    let bitmap = prev_pdf::engine::Bitmap {
                        width: frame.width,
                        height: frame.height,
                        pixels: frame.pixels,
                    };
                    let pdf = prev_pdf::image_page_document(&bitmap, image_page_size)
                        .map_err(|e| failed(e.to_string()))?;
                    Ok(Some((pdf, 1)))
                }
                _ => Err(failed("Only PDFs and images can be combined".to_owned())),
            }
        }
    }
}

/// Combines `sources` in order into a single validated in-memory PDF.
///
/// Locked PDFs are skipped and returned in `CombinedPdf::skipped_locked`. If
/// every input was locked or no valid inputs remain, returns `Err`.
pub fn combine_sources(
    sources: &[CombineSource],
    image_page_size: Size,
) -> Result<CombinedPdf, String> {
    if sources.is_empty() {
        return Err("No files selected to combine".to_owned());
    }
    let mut parts: Vec<(Vec<u8>, usize)> = Vec::with_capacity(sources.len());
    let mut skipped_locked = Vec::new();
    for source in sources {
        match source_to_pdf_bytes(source, image_page_size)? {
            Some(part) => parts.push(part),
            None => {
                let name = match source {
                    CombineSource::Memory { name, .. } => name.clone(),
                    CombineSource::File { path, .. } => path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string()),
                };
                skipped_locked.push(name);
            }
        }
    }
    if parts.is_empty() {
        return Err(if skipped_locked.is_empty() {
            "No valid PDF or image files to combine".to_owned()
        } else {
            format!(
                "Could not combine because {} is password-protected",
                skipped_locked.join(", ")
            )
        });
    }

    let expected_pages: usize = parts.iter().map(|(_, count)| *count).sum();
    let combined_bytes = if parts.len() == 1 {
        parts.into_iter().next().unwrap().0
    } else {
        let mut iter = parts.into_iter();
        let (first_bytes, mut current_pages) = iter.next().unwrap();
        let mut doc: Box<dyn Document> = MupdfEngine
            .open_bytes(&first_bytes)
            .map_err(|e| format!("Could not prepare base PDF: {e}"))?;
        for (next_bytes, next_pages) in iter {
            let added = doc
                .insert_document(current_pages, &next_bytes)
                .map_err(|e| format!("Could not append pages: {e}"))?;
            if added != next_pages {
                return Err(format!(
                    "Page count mismatch while combining (expected +{next_pages}, got +{added})"
                ));
            }
            current_pages += added;
        }
        doc.copy_whole()
            .map_err(|e| format!("Could not write combined PDF: {e}"))?
    };

    // Validate the resulting PDF from scratch before returning or saving it.
    let validated = MupdfEngine
        .open_bytes(&combined_bytes)
        .map_err(|e| format!("Combined PDF failed validation: {e}"))?;
    let actual_pages = validated
        .page_count()
        .map_err(|e| format!("Combined PDF page count unreadable: {e}"))?;
    if actual_pages != expected_pages {
        return Err(format!(
            "Combined PDF validation mismatch (expected {expected_pages} pages, found {actual_pages})"
        ));
    }

    Ok(CombinedPdf {
        bytes: combined_bytes,
        total_pages: actual_pages,
        skipped_locked,
    })
}

/// Combines `paths` in order into a single validated in-memory PDF.
pub fn combine_paths(paths: &[PathBuf], image_page_size: Size) -> Result<CombinedPdf, String> {
    let sources: Vec<CombineSource> = paths
        .iter()
        .map(|path| CombineSource::File {
            path: path.clone(),
            expected_identity: None,
        })
        .collect();
    combine_sources(&sources, image_page_size)
}

/// Combines `sources` into a validated PDF at `target`, refusing to overwrite
/// any listed input (including locked or unreadable entries) and refusing to
/// clobber a file created or replaced at `target` since it was chosen.
pub fn combine_sources_to_file(
    sources: &[CombineSource],
    all_listed_paths: &[PathBuf],
    target: &Path,
    expected_target: Option<prev_store::atomic::FileIdentity>,
) -> Result<CombinedPdf, String> {
    if overwrites_input(target, all_listed_paths) {
        return Err(
            "Choose a new file name so none of your original files are overwritten.".to_owned(),
        );
    }
    let combined = combine_sources(sources, DEFAULT_PAGE_SIZE)?;
    let write_res =
        prev_store::atomic::write_if_unchanged(target, &combined.bytes, expected_target.as_ref());
    write_res.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "Another program created or changed a file at that name while combining — choose a new file name.".to_owned()
        } else {
            format!("Could not save combined PDF: {e}")
        }
    })?;
    Ok(combined)
}

/// Combines `paths` into a brand-new validated PDF at `target`, refusing to
/// overwrite any of the source files or any existing file at `target`.
#[cfg(test)]
pub fn combine_to_file(paths: &[PathBuf], target: &Path) -> Result<CombinedPdf, String> {
    let sources: Vec<CombineSource> = paths
        .iter()
        .map(|path| CombineSource::File {
            path: path.clone(),
            expected_identity: None,
        })
        .collect();
    combine_sources_to_file(&sources, paths, target, None)
}

/// Formats a byte count cleanly for the Combine Files sheet.
pub fn format_size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{} KB", (bytes + 500) / 1_000)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_sample_pdf(path: &Path, pages: usize) {
        let bitmap = prev_pdf::engine::Bitmap {
            width: 32,
            height: 32,
            pixels: vec![220; 32 * 32 * 4],
        };
        let one = prev_pdf::image_page_document(&bitmap, DEFAULT_PAGE_SIZE).unwrap();
        let mut doc = MupdfEngine.open_bytes(&one).unwrap();
        for _ in 1..pages {
            doc.insert_blank_page(1, DEFAULT_PAGE_SIZE).unwrap();
        }
        std::fs::write(path, doc.copy_whole().unwrap()).unwrap();
    }

    fn write_sample_png(path: &Path) {
        ::image::RgbaImage::from_pixel(40, 30, ::image::Rgba([120, 120, 120, 255]))
            .save(path)
            .unwrap();
    }

    #[test]
    fn combines_pdfs_and_images_and_validates_exact_page_count() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.pdf");
        let b = dir.path().join("photo.png");
        let c = dir.path().join("c.pdf");
        let out = dir.path().join("Combined.pdf");
        write_sample_pdf(&a, 2);
        write_sample_png(&b);
        write_sample_pdf(&c, 3);

        let a_before = std::fs::read(&a).unwrap();
        let result = combine_to_file(&[a.clone(), b.clone(), c.clone()], &out).unwrap();
        assert_eq!(result.total_pages, 6);
        assert!(result.skipped_locked.is_empty());

        // Reopen saved file independently and verify exact page count.
        let reopened = MupdfEngine.open(&out).unwrap();
        assert_eq!(reopened.page_count().unwrap(), 6);
        // Originals stay byte-for-byte untouched.
        assert_eq!(std::fs::read(&a).unwrap(), a_before);
    }

    #[test]
    fn refuses_to_overwrite_any_input_file() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.pdf");
        let b = dir.path().join("b.pdf");
        write_sample_pdf(&a, 1);
        write_sample_pdf(&b, 2);
        let original = std::fs::read(&a).unwrap();

        let err = combine_to_file(&[a.clone(), b.clone()], &a).unwrap_err();
        assert!(err.contains("original files"), "{err}");
        assert_eq!(std::fs::read(&a).unwrap(), original);
    }

    #[test]
    fn skips_password_protected_pdf_and_reports_it_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain.pdf");
        let locked = dir.path().join("secret.pdf");
        write_sample_pdf(&plain, 2);

        // Encrypt a 1-page PDF with AES-256.
        let mut doc = MupdfEngine.open(&plain).unwrap();
        let encrypted = doc
            .export(&prev_pdf::engine::ExportOptions {
                password: Some("hunter2".to_owned()),
                ..Default::default()
            })
            .unwrap();
        std::fs::write(&locked, encrypted).unwrap();

        assert_eq!(probe_entry(locked.clone()).pages, EntryKind::LockedPdf);
        let combined = combine_paths(&[plain, locked], DEFAULT_PAGE_SIZE).unwrap();
        assert_eq!(combined.total_pages, 2);
        assert_eq!(combined.skipped_locked, vec!["secret.pdf".to_owned()]);
    }
}
