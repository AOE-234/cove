//! Format, quality and size choices shared by picture and Markdown exports.

use prev_image::ImageFormat;
use prev_image::encode::{DEFAULT_JPEG_QUALITY, SaveFormat};
use std::path::Path;

/// Export formats as (choice id, format name, extension).
pub const EXPORT_FORMATS: &[(&str, &str, &str)] = &[
    ("png", "PNG", "png"),
    ("jpeg", "JPEG", "jpg"),
    ("webp", "WebP", "webp"),
    ("tiff", "TIFF", "tiff"),
    ("bmp", "BMP", "bmp"),
];

/// Sizes an SVG drawing exports at, as (choice id, pixels per point of
/// the drawing).
pub const SVG_SIZES: &[(&str, f32)] = &[("1", 1.0), ("2", 2.0), ("3", 3.0)];

pub fn svg_scale_for_choice(choice: &str) -> f32 {
    SVG_SIZES
        .iter()
        .find(|(id, ..)| *id == choice)
        .map_or(2.0, |(_, scale)| *scale)
}

/// Background fill choices for SVG export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SvgBackground {
    #[default]
    Transparent,
    White,
    Black,
}

impl SvgBackground {
    pub const ALL: [Self; 3] = [Self::Transparent, Self::White, Self::Black];

    pub fn id(self) -> &'static str {
        match self {
            Self::Transparent => "transparent",
            Self::White => "white",
            Self::Black => "black",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "white" => Self::White,
            "black" => Self::Black,
            _ => Self::Transparent,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Transparent => "Transparent",
            Self::White => "White",
            Self::Black => "Black",
        }
    }

    pub fn rgb(self) -> Option<[u8; 3]> {
        match self {
            Self::Transparent => None,
            Self::White => Some([255, 255, 255]),
            Self::Black => Some([0, 0, 0]),
        }
    }
}

/// Suggested filename for SVG export, its size after it: `@2x`, `@3x` or
/// `-WxH`.
pub fn svg_export_name(
    path: &Path,
    format_choice: &str,
    size_choice: &str,
    custom_dims: Option<(u32, u32)>,
) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".into());
    let ext = format_extension(format_choice);
    match size_choice {
        "2" => format!("{stem}@2x.{ext}"),
        "3" => format!("{stem}@3x.{ext}"),
        "custom" => match custom_dims {
            Some((w, h)) => format!("{stem}-{w}x{h}.{ext}"),
            None => format!("{stem}.{ext}"),
        },
        _ => format!("{stem}.{ext}"),
    }
}

/// JPEG quality choices as (choice id, quality).
pub const JPEG_QUALITIES: &[(&str, u8)] = &[
    ("low", 50),
    ("medium", 75),
    ("high", DEFAULT_JPEG_QUALITY),
    ("best", 98),
];

/// The label of a JPEG quality choice.
pub fn quality_label(choice: &str) -> String {
    match choice {
        "low" => crate::fl!("export-quality-low"),
        "medium" => crate::fl!("export-quality-medium"),
        "best" => crate::fl!("export-quality-best"),
        _ => crate::fl!("export-quality-high"),
    }
}

/// The label of an export size `scale` times the picture's own.
pub fn size_label(scale: f32) -> String {
    if scale == 1.0 {
        crate::fl!("export-size-actual")
    } else {
        crate::fl!("export-size-scale", scale = scale)
    }
}

pub const DEFAULT_QUALITY_CHOICE: &str = "high";

pub fn format_for_choice(format: &str, quality: &str) -> Option<SaveFormat> {
    let quality = JPEG_QUALITIES
        .iter()
        .find(|(id, ..)| *id == quality)
        .map_or(DEFAULT_JPEG_QUALITY, |(_, q)| *q);
    Some(match format {
        "png" => SaveFormat::Png,
        "jpeg" => SaveFormat::Jpeg { quality },
        "webp" => SaveFormat::WebP,
        "tiff" => SaveFormat::Tiff,
        "bmp" => SaveFormat::Bmp,
        _ => return None,
    })
}

/// The suggested export format: the same one if prev can write it,
/// otherwise JPEG, as Preview suggests for RAW and HEIC.
pub fn default_format_choice(format: ImageFormat, animated: bool) -> &'static str {
    match SaveFormat::for_saving(format, animated) {
        Some(SaveFormat::Png) => "png",
        Some(SaveFormat::WebP) => "webp",
        Some(SaveFormat::Tiff) => "tiff",
        Some(SaveFormat::Bmp) => "bmp",
        Some(SaveFormat::Jpeg { .. } | SaveFormat::Heic) | None => "jpeg",
    }
}

/// Whether the name's extension fits `format` (".jpeg" and ".jpg" both
/// fit JPEG, ".tif" and ".tiff" fit TIFF).
pub fn extension_matches(path: &Path, format: SaveFormat) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match (format, extension.as_deref()) {
        (SaveFormat::Jpeg { .. }, Some("jpg" | "jpeg")) => true,
        (SaveFormat::Tiff, Some("tif" | "tiff")) => true,
        (format, Some(extension)) => extension == format.extension(),
        (_, None) => false,
    }
}

/// The file extension for an export format choice.
pub fn format_extension(choice: &str) -> &'static str {
    EXPORT_FORMATS
        .iter()
        .find(|(id, ..)| *id == choice)
        .map_or("png", |(.., extension)| extension)
}

/// The menu label of a format choice, for messages.
pub fn format_label(choice: &str) -> String {
    match EXPORT_FORMATS.iter().find(|(id, ..)| *id == choice) {
        Some(("webp", ..)) => crate::fl!("export-format-webp"),
        Some((_, name, _)) => (*name).to_owned(),
        None => crate::fl!("export-format-unknown"),
    }
}

/// The suggested export name for `path` in the format `choice`.
pub fn export_name(path: &Path, choice: &str) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".into());
    format!("{stem}.{}", format_extension(choice))
}
