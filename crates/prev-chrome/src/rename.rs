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

/// Checks `typed` as a new name for `current_name`, and tidies it.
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
    let trimmed = windows_name(trimmed)?;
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
    } else {
        trimmed.to_owned()
    };

    if normalized.encode_utf16().count() > LONGEST_NAME {
        return Err(crate::fl!("rename-too-long"));
    }
    if normalized == current_name {
        return Ok(NameChoice::Unchanged);
    }
    Ok(NameChoice::Rename(normalized))
}

/// `name` without the dots Windows drops from a name's end, when it can be
/// a file's name there.
fn windows_name(name: &str) -> Result<&str, String> {
    if name.contains(|c: char| c.is_control() || r#"\*?"<>|"#.contains(c)) {
        return Err(crate::fl!("rename-bad-chars"));
    }
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return Err(crate::fl!("rename-empty"));
    }
    if names_a_device(name) {
        return Err(crate::fl!("rename-not-allowed"));
    }
    Ok(name)
}

/// The most letters Windows' drives keep of a file's name, counted as it
/// counts them.
pub(crate) const LONGEST_NAME: usize = 255;

/// Names that have been devices' since DOS, whatever extension follows.
pub(crate) fn names_a_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_ascii_uppercase();
    let numbered = |device| {
        stem.strip_prefix(device)
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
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
    fn names_windows_cannot_hold_are_refused_and_dots_at_the_end_go() {
        for bad in ["a\\b.pdf", "what?.pdf", "a*.pdf", "\"a\".pdf", "a|b", "<a>"] {
            assert_eq!(
                validate_name(bad, "x.pdf"),
                Err(crate::fl!("rename-bad-chars")),
                "{bad}"
            );
        }
        for device in ["con.pdf", "NUL", "com3.pdf", "LPT9 .pdf"] {
            let refused = Err(crate::fl!("rename-not-allowed"));
            assert_eq!(validate_name(device, "x.pdf"), refused, "{device}");
        }
        for (typed, kept) in [("Quiz 3...", "Quiz 3.pdf"), ("Contest", "Contest.pdf")] {
            assert_eq!(
                validate_name(typed, "x.pdf"),
                Ok(NameChoice::Rename(kept.into()))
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
        for dotted in [".hidden.pdf", ".pdf"] {
            assert_eq!(
                validate_name(dotted, "a.pdf"),
                Err(crate::fl!("rename-leading-dot")),
                "{dotted}"
            );
        }
        for wrong in ["notes.txt", "essay.docx", "scan.png", "clip.mp4"] {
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
    fn a_name_has_at_most_255_letters_with_its_ending_in_any_alphabet() {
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
        // Three bytes each in the file's text, but one letter to Windows.
        let kept = "성".repeat(251);
        assert_eq!(
            validate_name(&kept, "a.pdf"),
            Ok(NameChoice::Rename(format!("{kept}.pdf")))
        );
        // Windows counts an emoji as two.
        assert_eq!(
            validate_name(&"🎉".repeat(126), "a.pdf"),
            Err(crate::fl!("rename-too-long"))
        );
    }
}
