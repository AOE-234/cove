//! Name validation and normalization for renaming an open PDF from the reading
//! bar's name popover.

use std::path::Path;

/// Validated rename target relative to the document's current filename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameChoice {
    /// The normalized name is byte-for-byte identical to the current filename.
    Unchanged,
    /// A valid new filename (no folder components).
    Rename(String),
}

/// Byte offset before the file's extension, for selecting the stem on open
/// while leaving `.pdf` visible and unselected.
pub fn stem_end_bytes(name: &str) -> usize {
    name.rfind('.')
        .filter(|&dot| dot > 0 && dot + 1 < name.len())
        .unwrap_or(name.len())
}

/// Short folder label shown on line 2 of the name popover, and the full
/// abbreviated path shown on hover.
pub fn folder_labels(path: &Path) -> (String, String) {
    let Some(parent) = path.parent() else {
        return (String::new(), String::new());
    };
    let short = parent
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| parent.display().to_string());
    let full = prev_store::paths::abbreviate_home(parent)
        .to_string_lossy()
        .into_owned();
    (short, full)
}

/// Validates and normalizes `typed` against `current_name` using the rules in
/// section 3 of the rename design paper.
pub fn validate_name(typed: &str, current_name: &str) -> Result<NameChoice, String> {
    let cleaned: String = typed
        .chars()
        .filter(|&c| !matches!(c, '\r' | '\n'))
        .collect();
    if cleaned.contains('\0') {
        return Err(crate::fl!("rename-not-allowed"));
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err(crate::fl!("rename-empty"));
    }
    if trimmed.contains('/') || trimmed.contains(':') {
        return Err(crate::fl!("rename-bad-chars"));
    }
    if trimmed.starts_with('.') {
        return Err(crate::fl!("rename-leading-dot"));
    }

    let original_is_pdf = current_name.len() > 4
        && current_name.as_bytes()[current_name.len() - 4..].eq_ignore_ascii_case(b".pdf");

    let normalized = if original_is_pdf {
        match trimmed.rfind('.') {
            Some(dot) if dot > 0 => {
                let ext = &trimmed[dot + 1..];
                if ext.eq_ignore_ascii_case("pdf") {
                    trimmed.to_owned()
                } else if looks_like_extension(ext) {
                    return Err(crate::fl!("rename-keep-pdf"));
                } else {
                    format!("{trimmed}.pdf")
                }
            }
            _ => format!("{trimmed}.pdf"),
        }
    } else if let Some(ext) = Path::new(current_name).extension().and_then(|e| e.to_str())
        && crate::filetype::EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
        && !trimmed
            .rsplit_once('.')
            .is_some_and(|(_, ext)| is_file_type(ext))
    {
        format!("{trimmed}.{ext}")
    } else {
        trimmed.to_owned()
    };

    if normalized.len() > 255 {
        return Err(crate::fl!("rename-too-long"));
    }
    if normalized == current_name {
        return Ok(NameChoice::Unchanged);
    }
    Ok(NameChoice::Rename(normalized))
}

/// Whether the text after the final dot names a type of file, for a photo or
/// Markdown file, whose ending may be changed on purpose.
fn is_file_type(ext: &str) -> bool {
    const OTHERS: &[&str] = &[
        "txt", "text", "rtf", "html", "htm", "doc", "docx", "pages", "odt", "csv",
    ];
    (crate::filetype::EXTENSIONS.iter().chain(OTHERS)).any(|known| ext.eq_ignore_ascii_case(known))
}

/// Whether the text after the final dot looks like a replacement file
/// extension (such as `txt`, `docx`, `png`, `mp4`) rather than part of a
/// title or version number (such as `Quiz 3.5` or `Dr. Smith`).
fn looks_like_extension(ext: &str) -> bool {
    !ext.is_empty()
        && ext.len() <= 10
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
        && ext.chars().any(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_keeps_a_supported_extension_when_omitted() {
        use crate::rename_macos::{RenameMove, rename_file};
        let dir = tempfile::tempdir().unwrap();
        for ext in ["pdf", "md", "jpg", "svg"] {
            let name = format!("essay.{ext}");
            let old = dir.path().join(&name);
            std::fs::write(&old, b"student A").unwrap();
            let NameChoice::Rename(next) = validate_name("Blue Cove", &name).unwrap() else {
                panic!()
            };
            let new = dir.path().join(next);
            assert!(matches!(
                rename_file(
                    &old,
                    &new,
                    Some(prev_pdf::worker::FileStamp::of_path(&old).unwrap())
                ),
                RenameMove::Moved { .. }
            ));
            assert_eq!(
                std::fs::read(dir.path().join(format!("Blue Cove.{ext}"))).unwrap(),
                b"student A"
            );
        }
        assert_eq!(
            validate_name("essay.txt", "essay.md"),
            Ok(NameChoice::Rename("essay.txt".into()))
        );
    }

    #[test]
    fn a_dot_inside_a_name_keeps_the_ending_of_a_photo_or_note() {
        // only: PDFs have a test of their own.
        for (typed, current, wanted) in [
            ("Dr.Smith", "essay.md", "Dr.Smith.md"),
            ("Essay v1.2b", "essay.md", "Essay v1.2b.md"),
            ("Quiz 3.b", "scan.JPG", "Quiz 3.b.JPG"),
            ("essay.HTML", "essay.md", "essay.HTML"),
            ("scan.png", "scan.jpg", "scan.png"),
        ] {
            assert_eq!(
                validate_name(typed, current),
                Ok(NameChoice::Rename(wanted.into())),
                "{typed}"
            );
        }
    }

    #[test]
    fn stem_selection_leaves_extension_unselected() {
        assert_eq!(
            &"Coastal survey.pdf"[..stem_end_bytes("Coastal survey.pdf")],
            "Coastal survey"
        );
        assert_eq!(
            &"Quiz 3.5.pdf"[..stem_end_bytes("Quiz 3.5.pdf")],
            "Quiz 3.5"
        );
        assert_eq!(&"café.pdf"[..stem_end_bytes("café.pdf")], "café");
        assert_eq!(&"handout"[..stem_end_bytes("handout")], "handout");
        assert_eq!(&".hidden"[..stem_end_bytes(".hidden")], ".hidden");
    }

    #[test]
    fn rejects_empty_separators_dots_nul_and_wrong_extensions() {
        assert_eq!(validate_name("", "a.pdf"), Err(crate::fl!("rename-empty")));
        assert_eq!(
            validate_name("   \n\r  ", "a.pdf"),
            Err(crate::fl!("rename-empty"))
        );
        assert_eq!(
            validate_name("a/b.pdf", "a.pdf"),
            Err(crate::fl!("rename-bad-chars"))
        );
        assert_eq!(
            validate_name("a:b.pdf", "a.pdf"),
            Err(crate::fl!("rename-bad-chars"))
        );
        assert_eq!(
            validate_name("bad\0name.pdf", "a.pdf"),
            Err(crate::fl!("rename-not-allowed"))
        );
        for dotted in [".hidden.pdf", ".", "..", ".pdf"] {
            assert_eq!(
                validate_name(dotted, "a.pdf"),
                Err(crate::fl!("rename-leading-dot")),
                "{dotted}"
            );
        }
        for wrong in [
            "notes.txt",
            "essay.docx",
            "scan.png",
            "clip.mp4",
            "Dr.Smith",
        ] {
            assert_eq!(
                validate_name(wrong, "a.pdf"),
                Err(crate::fl!("rename-keep-pdf")),
                "{wrong}"
            );
        }
    }

    #[test]
    fn keeps_or_appends_pdf_extension_and_respects_no_extension_originals() {
        assert_eq!(
            validate_name("Blue Cove", "student.pdf"),
            Ok(NameChoice::Rename("Blue Cove.pdf".into()))
        );
        assert_eq!(
            validate_name("Quiz 3.5", "student.pdf"),
            Ok(NameChoice::Rename("Quiz 3.5.pdf".into()))
        );
        assert_eq!(
            validate_name("Dr. Smith", "student.pdf"),
            Ok(NameChoice::Rename("Dr. Smith.pdf".into()))
        );
        assert_eq!(
            validate_name("Blue\nCove.pdf", "student.pdf"),
            Ok(NameChoice::Rename("BlueCove.pdf".into()))
        );
        assert_eq!(
            validate_name("student.pdf", "student.pdf"),
            Ok(NameChoice::Unchanged)
        );
        assert_eq!(
            validate_name("Student.pdf", "student.pdf"),
            Ok(NameChoice::Rename("Student.pdf".into()))
        );
        assert_eq!(
            validate_name("quiz.PDF", "quiz.pdf"),
            Ok(NameChoice::Rename("quiz.PDF".into()))
        );
        // Original had no .pdf extension: do not force one.
        assert_eq!(
            validate_name("handout_2", "handout"),
            Ok(NameChoice::Rename("handout_2".into()))
        );
    }

    #[test]
    fn enforces_255_utf8_byte_limit_after_appending_pdf() {
        let ok_stem = "a".repeat(251);
        assert_eq!(
            validate_name(&ok_stem, "a.pdf"),
            Ok(NameChoice::Rename(format!("{ok_stem}.pdf")))
        );
        let long_stem = "a".repeat(252);
        assert_eq!(
            validate_name(&long_stem, "a.pdf"),
            Err(crate::fl!("rename-too-long"))
        );
        // Multi-byte UTF-8: 126 * 2 bytes = 252 + 4 (".pdf") = 256 bytes > 255.
        let multibyte = "é".repeat(126);
        assert_eq!(
            validate_name(&multibyte, "a.pdf"),
            Err(crate::fl!("rename-too-long"))
        );
        let multibyte_ok = "é".repeat(125);
        assert_eq!(
            validate_name(&multibyte_ok, "a.pdf"),
            Ok(NameChoice::Rename(format!("{multibyte_ok}.pdf")))
        );
    }
}
