//! An empty, damaged or unreadable file opens as what its name says it is. Its
//! reader then says what is wrong and keeps the way to the next file.
use super::*;

type Kind = Result<Option<FileKind>, String>;

/// Whether the file's contents are still in iCloud. Reading one would wait for
/// its download.
pub(in crate::app) fn in_the_cloud(file: &std::fs::Metadata) -> bool {
    use std::os::darwin::fs::MetadataExt;
    /// `<sys/stat.h>`
    const SF_DATALESS: u32 = 0x4000_0000;
    file.st_flags() & SF_DATALESS != 0
}

pub(in crate::app) fn or_by_name(kind: Kind, path: &Path) -> Kind {
    match kind {
        Ok(Some(_)) => kind,
        _ if !path.is_file() => kind,
        _ => by_name(path).map_or(kind, |named| Ok(Some(named))),
    }
}

#[cfg(headless)]
pub(in crate::app) fn detect(path: &Path) -> Kind {
    let kind = filetype::detect_path(path).map_err(|error| error.to_string());
    or_by_name(kind, path)
}

fn by_name(path: &Path) -> Option<FileKind> {
    match image_window::image_source_by_extension(path) {
        Some(Source::Raster(format)) => Some(FileKind::Image(format)),
        Some(Source::Svg) => Some(FileKind::Svg),
        None => match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pdf" => Some(FileKind::Pdf),
            ext => filetype::detect(&[], Some(ext)),
        },
    }
}
