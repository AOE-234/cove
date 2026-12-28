//! Writes the words of a mark. Those that did not change since they were read
//! are left alone: in what was read, a letter that cannot be read has a stand-in,
//! which must not replace it in the file. Without runs, a `/DS` left behind would
//! have MuPDF lay the plain text out in an old style.

use super::*;

pub(super) fn write_subject(object: &mut PdfObject, annotation: &Annotation) -> Result<()> {
    match &annotation.subject {
        Some(subject) => object.dict_put("Subj", PdfObject::new_string(subject)?)?,
        None => object.dict_delete("Subj")?,
    }
    Ok(())
}

pub(super) fn write_text_properties(
    annot: &mut PdfAnnotation,
    annotation: &Annotation,
    original: Option<&Annotation>,
) -> Result<()> {
    if original.is_none_or(|o| o.contents != annotation.contents || o.runs != annotation.runs) {
        annot.set_contents(&annotation.contents)?;
    }
    if original.is_none_or(|original| original.subject != annotation.subject) {
        write_subject(&mut annot.object(), annotation)?;
    }
    if let Some(author) = &annotation.author
        && original.is_none_or(|original| original.author != annotation.author)
    {
        annot.set_author(author)?;
    }
    Ok(())
}

/// A text box's runs as `/RC` and its style as `/DS`. Written last:
/// setting the contents or the default appearance drops both.
pub(super) fn write_rich_text(annot: &mut PdfAnnotation, annotation: &Annotation) -> Result<()> {
    let mut object = annot.object();
    if rich::is_styled(&annotation.runs) {
        object.dict_put(
            "RC",
            PdfObject::new_string(&rich::to_xhtml(&annotation.runs))?,
        )?;
        object.dict_put(
            "DS",
            PdfObject::new_string(&rich::default_style(&annotation.style))?,
        )?;
    } else {
        object.dict_delete("DS")?;
    }
    Ok(())
}
