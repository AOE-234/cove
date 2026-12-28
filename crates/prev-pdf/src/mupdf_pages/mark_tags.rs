//! The tag for accessibility about a mark that is deleted. It leads to the mark
//! and repeats its words, so that both would stay in the file.

use super::*;
use crate::annotation::{Removed, RemovedTag};

/// Takes what is `removed` out of the tags the document lists for it, with the
/// words there, and notes in `removed` how to put them back. A signed document
/// stays as it is: a save only adds to it, and keeps the old words in any case.
pub(crate) fn untag(document: &PdfDocument, removed: &mut Removed) -> Result<()> {
    let Some(tree) = document.catalog()?.get_dict("StructTreeRoot")? else {
        return Ok(());
    };
    for entry in removed.0.entries.into_iter().flatten() {
        let mark = document.new_indirect(entry.object, 0)?;
        let Some(key) = mark.get_dict("StructParent")? else {
            continue;
        };
        let Some(mut tag) = listed_tag(&tree, key.as_int()?)? else {
            continue;
        };
        let mut places = Vec::new();
        for (place, kid) in kids(&tag)? {
            let target = kid.get_dict("Obj")?;
            if target.is_some_and(|target| target.as_indirect().ok() == Some(entry.object)) {
                places.push(place);
            }
        }
        if places.is_empty() || is_signed(document)? {
            continue;
        }
        let mut words = Vec::new();
        for key in TAG_WORDS {
            let value = tag.get_dict(key)?;
            if let Some(value) = value.map(|value| value.resolve()).transpose()?.flatten() {
                let mut text = String::new();
                write_pdf_text(&value, &mut text, &mut Vec::new(), false)?;
                words.push((key, text));
            }
        }
        removed.0.tags.push(RemovedTag {
            object: tag.as_indirect()?,
            mark: entry.object,
            places: places.clone(),
            words,
        });
        drop_words(&mut tag)?;
        for (place, mut kid) in kids(&tag)? {
            if places.contains(&place) {
                kid.dict_delete("Obj")?;
            }
        }
    }
    Ok(())
}

/// Puts back what [`untag`] took out of the tags.
pub(crate) fn retag(document: &PdfDocument, removed: &Removed) -> Result<()> {
    for tag in &removed.0.tags {
        let mut object = document.new_indirect(tag.object, 0)?;
        if name(&object, "S").is_none() {
            continue;
        }
        for (key, text) in &tag.words {
            object.dict_put(*key, document.new_object_from_str(text)?)?;
        }
        for (place, mut kid) in kids(&object)? {
            if tag.places.contains(&place) && kid.is_dict()? && kid.get_dict("Obj")?.is_none() {
                kid.dict_put("Obj", document.new_indirect(tag.mark, 0)?)?;
            }
        }
    }
    Ok(())
}

/// The tag that the list in `tree` has for the mark numbered `key` there.
fn listed_tag(tree: &PdfObject, key: i32) -> Result<Option<PdfObject>> {
    let mut seen = HashSet::new();
    let mut stack: Vec<_> = tree.get_dict("ParentTree")?.into_iter().collect();
    while let Some(node) = stack.pop() {
        if node.is_indirect()? && !seen.insert(node.as_indirect()?) {
            continue;
        }
        if let Some(kids) = node.get_dict("Kids")? {
            for index in 0..kids.len()? {
                stack.extend(kids.get_array(index as i32)?);
            }
        }
        let Some(entries) = node.get_dict("Nums")? else {
            continue;
        };
        for index in (0..entries.len()? as i32).step_by(2) {
            let found = entries.get_array(index)?;
            if found.is_some_and(|found| found.as_int().ok() == Some(key)) {
                let tag = entries.get_array(index + 1)?;
                return Ok(tag.filter(|tag| {
                    tag.is_indirect().unwrap_or(false) && tag.is_dict().unwrap_or(false)
                }));
            }
        }
    }
    Ok(None)
}

/// What `tag` holds, each with its place in the list, or without one if it is
/// alone.
fn kids(tag: &PdfObject) -> Result<Vec<(Option<i32>, PdfObject)>> {
    let Some(kids) = tag.get_dict("K")? else {
        return Ok(Vec::new());
    };
    if !kids.is_array()? {
        return Ok(vec![(None, kids)]);
    }
    let mut each = Vec::new();
    for index in 0..kids.len()? as i32 {
        each.extend(kids.get_array(index)?.map(|kid| (Some(index), kid)));
    }
    Ok(each)
}
