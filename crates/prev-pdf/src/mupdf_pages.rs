//! Page operations, redaction and export with MuPDF.

use std::collections::{HashMap, HashSet};

use mupdf::pdf::{
    Encryption, InsertPdfOptions, InsertPosition, PageSelection, PdfAnnotationType, PdfDocument,
    PdfObject, PdfRedactImageMethod, PdfRedactLineArtMethod, PdfRedactOptions, PdfRedactTextMethod,
    PdfWriteOptions, Permission,
};
use mupdf::{Buffer, Size as MupdfSize};

use crate::engine::{
    CropBox, DetachedField, Error, ExportOptions, FieldList, KeptObject, KeptObjects, Reduce,
    RemovedPage, Result,
};
use crate::geometry::{Rect, Size};
use crate::mupdf_annotations::Space;

fn engine_error(error: mupdf::Error) -> Error {
    Error::Engine(error.to_string())
}

fn page_count(document: &PdfDocument) -> Result<usize> {
    document
        .page_count()
        .map(|count| count.max(0) as usize)
        .map_err(engine_error)
}

fn check_page(document: &PdfDocument, page: usize) -> Result<i32> {
    if page >= page_count(document)? {
        return Err(Error::PageOutOfRange(page));
    }
    Ok(page as i32)
}

/// The document's page labels, written out, to put back after MuPDF
/// adjusts them.
fn page_labels(document: &PdfDocument) -> Result<Option<String>> {
    let catalog = document.catalog().map_err(engine_error)?;
    let labels = catalog
        .get_dict("PageLabels")
        .map_err(engine_error)?
        .map(|labels| labels.resolve())
        .transpose()
        .map_err(engine_error)?
        .flatten();
    Ok(labels.map(|labels| labels.to_string()))
}

fn set_page_labels(document: &PdfDocument, labels: Option<&str>) -> Result<()> {
    let mut catalog = document.catalog().map_err(engine_error)?;
    match labels {
        Some(labels) => catalog
            .dict_put(
                "PageLabels",
                document.new_object_from_str(labels).map_err(engine_error)?,
            )
            .map_err(engine_error),
        None => catalog.dict_delete("PageLabels").map_err(engine_error),
    }
}

/// Runs a page tree change that MuPDF follows by shifting page label
/// ranges. In a document without labels it makes some up, numbering
/// pages from 1 again where one was inserted at the start; those go.
fn keeping_labels<T>(
    document: &mut PdfDocument,
    change: impl FnOnce(&mut PdfDocument) -> Result<T>,
) -> Result<T> {
    let before = page_labels(document)?;
    let result = change(document)?;
    if before.is_none() && page_labels(document)?.is_some() {
        set_page_labels(document, None)?;
    }
    Ok(result)
}

pub(crate) fn rotate_page(document: &PdfDocument, page: usize, quarter_turns: i32) -> Result<()> {
    let index = check_page(document, page)?;
    let mut pdf_page = document.load_pdf_page(index).map_err(engine_error)?;
    let rotation = pdf_page.rotation().map_err(engine_error)?;
    let turned = (rotation + quarter_turns * 90).rem_euclid(360);
    pdf_page.set_rotation(turned).map_err(engine_error)
}

pub(crate) fn remove_page(document: &mut PdfDocument, page: usize) -> Result<RemovedPage> {
    let index = check_page(document, page)?;
    let reference = document.find_page(index).map_err(engine_error)?;
    let object = reference.as_indirect().map_err(engine_error)?;
    if object <= 0 {
        return Err(Error::Engine("the page is not an indirect object".into()));
    }
    let widgets = page_widgets(&reference)?;
    keeping_labels(document, |document| {
        document.delete_page(index).map_err(engine_error)
    })?;
    let fields = detach_fields(document, &widgets)?;
    let roots = std::iter::once(object).chain(fields.iter().map(|field| field.object));
    let kept = keep_objects(document, roots, object)?;
    Ok(RemovedPage {
        object,
        fields,
        kept,
    })
}

/// At most this many objects are kept for one removed page.
const KEEP_LIMIT: usize = 50_000;

/// Whether `object` is a page or a node of the page tree.
fn is_page_node(object: &PdfObject) -> Result<bool> {
    Ok(object
        .get_dict("Type")
        .map_err(engine_error)?
        .and_then(|kind| kind.as_name().ok())
        .is_some_and(|name| name == b"Page" || name == b"Pages"))
}

/// Writes `object` as PDF text into `out`, every string in hex and every
/// name with odd bytes escaped, so the text is plain ASCII and reads back
/// exactly; the numbers of the objects it refers to go in `refs`, but for
/// those behind `Parent` and `P`, which lead out of a page's own objects.
fn write_pdf_text(
    object: &PdfObject,
    out: &mut String,
    refs: &mut Vec<i32>,
    follow: bool,
) -> Result<()> {
    use std::fmt::Write as _;
    if object.is_indirect().map_err(engine_error)? {
        let number = object.as_indirect().map_err(engine_error)?;
        let _ = write!(out, "{number} 0 R");
        if follow {
            refs.push(number);
        }
    } else if object.is_null().map_err(engine_error)? {
        out.push_str("null");
    } else if object.is_bool().map_err(engine_error)? {
        out.push_str(if object.as_bool().map_err(engine_error)? {
            "true"
        } else {
            "false"
        });
    } else if object.is_int().map_err(engine_error)? {
        let _ = write!(out, "{}", object.as_int().map_err(engine_error)?);
    } else if object.is_real().map_err(engine_error)? {
        let _ = write!(out, "{}", object.as_float().map_err(engine_error)?);
    } else if object.is_name().map_err(engine_error)? {
        write_name(&object.as_name().map_err(engine_error)?, out);
    } else if object.is_string().map_err(engine_error)? {
        out.push('<');
        for byte in object.as_bytes().map_err(engine_error)? {
            let _ = write!(out, "{byte:02X}");
        }
        out.push('>');
    } else if object.is_array().map_err(engine_error)? {
        out.push('[');
        for index in 0..object.len().map_err(engine_error)? {
            if let Some(item) = object.get_array(index as i32).map_err(engine_error)? {
                write_pdf_text(&item, out, refs, follow)?;
            } else {
                out.push_str("null");
            }
            out.push(' ');
        }
        out.push(']');
    } else if object.is_dict().map_err(engine_error)? {
        out.push_str("<<");
        for (key, value) in dict_entries(object)? {
            let key = key.as_name().map_err(engine_error)?;
            write_name(&key, out);
            out.push(' ');
            match value {
                Some(value) => {
                    let leads_out = key == b"Parent" || key == b"P";
                    write_pdf_text(&value, out, refs, follow && !leads_out)?;
                }
                None => out.push_str("null"),
            }
            out.push(' ');
        }
        out.push_str(">>");
    } else {
        out.push_str("null");
    }
    Ok(())
}

/// The entries of dictionary `object`, in order: each key and its value,
/// `None` for a PDF `null`. MuPDF hands a `null` value back as no object
/// at all, which the `mupdf` crate's own dictionary iterator reports as a
/// failed call ("An FFI function call returned a null ptr"). A file MuPDF
/// has written whole has such values wherever the original pointed at an
/// object it lacked, as the accessibility tags of PDFs made on an iPad do
/// (`/ParentTree 51 0 R` with no object 51): its next save stopped there
/// (wish 192). A `null` value means the same as no entry.
fn dict_entries(object: &PdfObject) -> Result<Vec<(PdfObject, Option<PdfObject>)>> {
    let mut entries = Vec::new();
    for index in 0..object.dict_len().map_err(engine_error)? {
        let index = index as i32;
        let Some(key) = object.get_dict_key(index).map_err(engine_error)? else {
            continue;
        };
        let value = object.get_dict_val(index).map_err(engine_error)?;
        entries.push((key, value));
    }
    Ok(entries)
}

fn write_name(name: &[u8], out: &mut String) {
    use std::fmt::Write as _;
    out.push('/');
    for &byte in name {
        if byte.is_ascii_alphanumeric() || b"-_.+*".contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "#{byte:02X}");
        }
    }
}

/// The objects of removed page `page` and of the fields taken off with it
/// (`roots`), and those they lead to, as they are now: not other pages, the
/// page tree, or what a field's parent or a widget's page leads to, which
/// stay in the document. Kept in memory only, for undo.
fn keep_objects(
    document: &PdfDocument,
    roots: impl IntoIterator<Item = i32>,
    page: i32,
) -> Result<KeptObjects> {
    let mut stack: Vec<i32> = roots.into_iter().collect();
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    while let Some(number) = stack.pop() {
        if number <= 0 || !seen.insert(number) || kept.len() >= KEEP_LIMIT {
            continue;
        }
        let reference = document.new_indirect(number, 0).map_err(engine_error)?;
        let Some(object) = reference.resolve().map_err(engine_error)? else {
            continue;
        };
        if object.is_null().map_err(engine_error)? || number != page && is_page_node(&object)? {
            continue;
        }
        let mut text = String::new();
        let mut refs = Vec::new();
        write_pdf_text(&object, &mut text, &mut refs, true)?;
        let stream = if reference.is_stream().map_err(engine_error)? {
            Some(reference.read_raw_stream().map_err(engine_error)?)
        } else {
            None
        };
        kept.push(KeptObject {
            number,
            text,
            stream,
        });
        stack.extend(refs);
    }
    Ok(KeptObjects(std::sync::Arc::new(kept)))
}

/// Puts back, under their own numbers, the kept objects a save has left
/// out of the document; those still in it are left as they are.
fn put_back(document: &mut PdfDocument, kept: &KeptObjects) -> Result<()> {
    for object in kept.0.iter() {
        let mut reference = document
            .new_indirect(object.number, 0)
            .map_err(engine_error)?;
        let present = reference
            .resolve()
            .map_err(engine_error)?
            .is_some_and(|value| !value.is_null().unwrap_or(true));
        if present {
            continue;
        }
        while document.xref_len().map_err(engine_error)? <= object.number as usize {
            document.create_object().map_err(engine_error)?;
        }
        let value = document
            .new_object_from_str(&object.text)
            .map_err(engine_error)?;
        reference.write_object(&value).map_err(engine_error)?;
        if let Some(bytes) = &object.stream {
            reference
                .write_raw_stream_buffer(&Buffer::from_bytes(bytes).map_err(engine_error)?)
                .map_err(engine_error)?;
        }
    }
    Ok(())
}

/// At most this many bytes of objects are kept from what a save left out.
const LEFT_OUT_LIMIT: usize = 256 << 20;

/// What a save of `document` written whole leaves out but the document
/// still has: objects nothing leads to any more, such as an annotation
/// removed (which undo can put back) or the look of a grade typed over.
/// With them go those of `carried`, left out by an earlier save and not
/// put back since. Kept in memory only (wish 181).
pub(crate) fn left_out(
    document: &PdfDocument,
    carried: Option<&KeptObjects>,
) -> Result<Option<KeptObjects>> {
    let mut reachable = HashSet::new();
    walk_objects(document, |number, _| {
        reachable.insert(number);
        Ok(())
    })?;
    let mut kept = Vec::new();
    let mut size = 0;
    let mut numbers = HashSet::new();
    for number in 1..document.xref_len().map_err(engine_error)? as i32 {
        if reachable.contains(&number) || size >= LEFT_OUT_LIMIT {
            continue;
        }
        let reference = document.new_indirect(number, 0).map_err(engine_error)?;
        let Some(object) = reference.resolve().map_err(engine_error)? else {
            continue;
        };
        if object.is_null().map_err(engine_error)? {
            continue;
        }
        let mut text = String::new();
        write_pdf_text(&object, &mut text, &mut Vec::new(), false)?;
        let stream = if reference.is_stream().map_err(engine_error)? {
            Some(reference.read_raw_stream().map_err(engine_error)?)
        } else {
            None
        };
        size += text.len() + stream.as_ref().map_or(0, Vec::len);
        numbers.insert(number);
        kept.push(KeptObject {
            number,
            text,
            stream,
        });
    }
    if let Some(carried) = carried {
        for object in carried.0.iter() {
            let present = document
                .new_indirect(object.number, 0)
                .and_then(|reference| reference.resolve())
                .map_err(engine_error)?
                .is_some_and(|value| !value.is_null().unwrap_or(true));
            if !present && numbers.insert(object.number) {
                kept.push(object.clone());
            }
        }
    }
    Ok((!kept.is_empty()).then(|| KeptObjects(std::sync::Arc::new(kept))))
}

/// Keeps the numbers of `kept` from going to new objects in `document`,
/// read back from a save that left them out, so putting them back later
/// cannot clash with an annotation added meanwhile.
pub(crate) fn reserve(document: &mut PdfDocument, kept: &KeptObjects) -> Result<()> {
    let highest = kept.0.iter().map(|object| object.number).max().unwrap_or(0);
    while document.xref_len().map_err(engine_error)? <= highest as usize {
        document.create_object().map_err(engine_error)?;
    }
    Ok(())
}

/// Puts back, of what a save left out (`kept`, see [`left_out`]), only
/// the objects `roots` lead to that the document no longer has: a note an
/// undo brings back and what it uses, such as its look and its pop-up.
/// Nothing else comes back, such as a page's text a redaction removed,
/// which a signed form's next save would otherwise append to the file
/// (wish 182). Returns what is still left out.
pub(crate) fn bring_back(
    document: &mut PdfDocument,
    kept: &KeptObjects,
    roots: &[i32],
) -> Result<KeptObjects> {
    let by_number: HashMap<i32, &KeptObject> = kept
        .0
        .iter()
        .map(|object| (object.number, object))
        .collect();
    let mut stack = roots.to_vec();
    let mut seen = HashSet::new();
    let mut chosen = Vec::new();
    while let Some(number) = stack.pop() {
        if number <= 0 || !seen.insert(number) || present(document, number)? {
            continue;
        }
        if let Some(object) = by_number.get(&number) {
            stack.extend(references(&object.text));
            chosen.push((*object).clone());
        }
    }
    put_back(document, &KeptObjects(std::sync::Arc::new(chosen)))?;
    let mut rest = Vec::new();
    for object in kept.0.iter() {
        if !present(document, object.number)? {
            rest.push(object.clone());
        }
    }
    Ok(KeptObjects(std::sync::Arc::new(rest)))
}

/// Whether `document` has an object numbered `number`.
pub(crate) fn present(document: &PdfDocument, number: i32) -> Result<bool> {
    Ok(document
        .new_indirect(number, 0)
        .and_then(|reference| reference.resolve())
        .map_err(engine_error)?
        .is_some_and(|value| !value.is_null().unwrap_or(true)))
}

/// The numbers of the objects PDF text written by [`write_pdf_text`]
/// refers to (`12 0 R`). Its strings are hex and its names escaped, so no
/// string or name can look like a reference.
fn references(text: &str) -> Vec<i32> {
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, '[' | ']' | '<' | '>'))
        .filter(|token| !token.is_empty())
        .collect();
    tokens
        .windows(3)
        .filter(|window| window[1] == "0" && window[2] == "R")
        .filter_map(|window| window[0].parse().ok())
        .collect()
}

/// Whether `document` is signed, or carries a signature-like grant
/// (`/Perms`, such as Adobe's for filling a form in Reader), which writing
/// it whole would break.
pub(crate) fn is_signed(document: &PdfDocument) -> Result<bool> {
    let root = document
        .trailer()
        .map_err(engine_error)?
        .get_dict("Root")
        .map_err(engine_error)?;
    let Some(root) = root else {
        return Ok(false);
    };
    if root.get_dict("Perms").map_err(engine_error)?.is_some() {
        return Ok(true);
    }
    let Some(form) = root.get_dict("AcroForm").map_err(engine_error)? else {
        return Ok(false);
    };
    let flags = form
        .get_dict("SigFlags")
        .map_err(engine_error)?
        .and_then(|flags| flags.as_int().ok())
        .unwrap_or(0);
    if flags & 1 != 0 {
        return Ok(true);
    }
    let Some(fields) = form.get_dict("Fields").map_err(engine_error)? else {
        return Ok(false);
    };
    let mut stack: Vec<(PdfObject, u32)> = (0..fields.len().map_err(engine_error)?)
        .filter_map(|index| fields.get_array(index as i32).ok().flatten())
        .map(|field| (field, 0))
        .collect();
    while let Some((field, depth)) = stack.pop() {
        let signature = field
            .get_dict_inheritable("FT")
            .ok()
            .flatten()
            .and_then(|kind| kind.as_name().ok())
            .is_some_and(|kind| kind == b"Sig");
        if signature && field.get_dict("V").map_err(engine_error)?.is_some() {
            return Ok(true);
        }
        if depth < FIELD_DEPTH
            && let Some(kids) = field.get_dict("Kids").map_err(engine_error)?
        {
            for index in 0..kids.len().map_err(engine_error)? {
                if let Some(kid) = kids.get_array(index as i32).map_err(engine_error)? {
                    stack.push((kid, depth + 1));
                }
            }
        }
    }
    Ok(false)
}

/// How deep a form's field tree is followed; deeper (or looping) trees
/// are left as they are.
const FIELD_DEPTH: u32 = 32;

/// Whether `object` is a form field's widget, the box drawn on a page.
fn is_widget(object: &PdfObject) -> Result<bool> {
    Ok(object
        .get_dict("Subtype")
        .map_err(engine_error)?
        .and_then(|kind| kind.as_name().ok().map(|name| name == b"Widget"))
        .unwrap_or(false))
}

/// The object numbers of the widgets on `page`.
fn page_widgets(page: &PdfObject) -> Result<HashSet<i32>> {
    let mut widgets = HashSet::new();
    let Some(annots) = page.get_dict("Annots").map_err(engine_error)? else {
        return Ok(widgets);
    };
    if !annots.is_array().map_err(engine_error)? {
        return Ok(widgets);
    }
    for index in 0..annots.len().map_err(engine_error)? {
        if let Some(annot) = annots.get_array(index as i32).map_err(engine_error)?
            && is_widget(&annot)?
        {
            let number = annot.as_indirect().unwrap_or(0);
            if number > 0 {
                widgets.insert(number);
            }
        }
    }
    Ok(widgets)
}

/// Whether field `node` has a widget on a page still in the document
/// (`live`), and whether it has one on the page just removed.
fn widgets_of(
    node: &PdfObject,
    live: &HashSet<i32>,
    removed: &HashSet<i32>,
    depth: u32,
) -> Result<(bool, bool)> {
    // Too deep to tell: it counts as still shown, so it stays.
    if depth > FIELD_DEPTH {
        return Ok((true, false));
    }
    let mut found = (false, false);
    if is_widget(node)? {
        let number = node.as_indirect().unwrap_or(0);
        if number > 0 {
            found.0 |= live.contains(&number);
            found.1 |= removed.contains(&number);
        } else {
            found.0 = true;
        }
    }
    if let Some(kids) = node.get_dict("Kids").map_err(engine_error)?
        && kids.is_array().map_err(engine_error)?
    {
        for index in 0..kids.len().map_err(engine_error)? {
            if let Some(kid) = kids.get_array(index as i32).map_err(engine_error)? {
                let (on_live, on_removed) = widgets_of(&kid, live, removed, depth + 1)?;
                found.0 |= on_live;
                found.1 |= on_removed;
            }
        }
    }
    Ok(found)
}

/// Takes off `list` (owned by `owner`) every field whose widgets were all
/// on the page just removed, and follows the fields that also have
/// widgets elsewhere down to theirs. What is taken off goes in `out`.
fn prune_fields(
    list: &mut PdfObject,
    owner: FieldList,
    live: &HashSet<i32>,
    removed: &HashSet<i32>,
    out: &mut Vec<DetachedField>,
    depth: u32,
) -> Result<()> {
    let mut index = 0;
    while index < list.len().map_err(engine_error)? {
        let Some(item) = list.get_array(index as i32).map_err(engine_error)? else {
            index += 1;
            continue;
        };
        let object = item.as_indirect().unwrap_or(0);
        let (on_live, on_removed) = widgets_of(&item, live, removed, depth)?;
        if on_removed && !on_live && object > 0 {
            list.array_delete(index as i32).map_err(engine_error)?;
            out.push(DetachedField {
                list: owner,
                index,
                object,
            });
            continue;
        }
        if on_removed
            && object > 0
            && depth < FIELD_DEPTH
            && let Some(mut kids) = item.get_dict("Kids").map_err(engine_error)?
            && kids.is_array().map_err(engine_error)?
        {
            prune_fields(
                &mut kids,
                FieldList::Kids(object),
                live,
                removed,
                out,
                depth + 1,
            )?;
        }
        index += 1;
    }
    Ok(())
}

/// The object numbers of `node` and every field and widget under it.
fn field_subtree(node: &PdfObject, out: &mut HashSet<i32>, depth: u32) -> Result<()> {
    let number = node.as_indirect().unwrap_or(0);
    if number > 0 && !out.insert(number) || depth > FIELD_DEPTH {
        return Ok(());
    }
    if let Some(kids) = node.get_dict("Kids").map_err(engine_error)?
        && kids.is_array().map_err(engine_error)?
    {
        for index in 0..kids.len().map_err(engine_error)? {
            if let Some(kid) = kids.get_array(index as i32).map_err(engine_error)? {
                field_subtree(&kid, out, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// After a page with the widgets `removed` has gone (wish 179): takes off
/// the form every field whose widgets were all on it, and those fields'
/// places in the calculation order, so nothing in the document leads to
/// them any more and a whole-file save leaves them out; a field with
/// widgets on other pages too stays, losing only the removed page's
/// widget. Says what it took, to put back.
fn detach_fields(document: &PdfDocument, removed: &HashSet<i32>) -> Result<Vec<DetachedField>> {
    let mut out = Vec::new();
    if removed.is_empty() {
        return Ok(out);
    }
    let catalog = document.catalog().map_err(engine_error)?;
    let Some(form) = catalog.get_dict("AcroForm").map_err(engine_error)? else {
        return Ok(out);
    };
    let mut live = HashSet::new();
    for index in 0..page_count(document)? {
        let page = document.find_page(index as i32).map_err(engine_error)?;
        live.extend(page_widgets(&page)?);
    }
    if let Some(mut fields) = form.get_dict("Fields").map_err(engine_error)?
        && fields.is_array().map_err(engine_error)?
    {
        prune_fields(&mut fields, FieldList::Fields, &live, removed, &mut out, 0)?;
    }
    if out.is_empty() {
        return Ok(out);
    }
    if let Some(mut order) = form.get_dict("CO").map_err(engine_error)?
        && order.is_array().map_err(engine_error)?
    {
        let mut gone = HashSet::new();
        for field in &out {
            let node = document
                .new_indirect(field.object, 0)
                .map_err(engine_error)?;
            field_subtree(&node, &mut gone, 0)?;
        }
        let mut index = 0;
        while index < order.len().map_err(engine_error)? {
            let object = order
                .get_array(index as i32)
                .map_err(engine_error)?
                .map_or(0, |entry| entry.as_indirect().unwrap_or(0));
            if object > 0 && gone.contains(&object) {
                order.array_delete(index as i32).map_err(engine_error)?;
                out.push(DetachedField {
                    list: FieldList::Calculation,
                    index,
                    object,
                });
            } else {
                index += 1;
            }
        }
    }
    Ok(out)
}

/// The array of `key` in `owner`, made empty there first if missing.
fn array_in(document: &PdfDocument, owner: &mut PdfObject, key: &str) -> Result<PdfObject> {
    if let Some(list) = owner.get_dict(key).map_err(engine_error)?
        && list.is_array().map_err(engine_error)?
    {
        return Ok(list);
    }
    owner
        .dict_put(key, document.new_array().map_err(engine_error)?)
        .map_err(engine_error)?;
    owner
        .get_dict(key)
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine(format!("could not add {key}")))
}

/// Puts object `object` into `list` at `index` (or at its end).
fn insert_at(
    document: &PdfDocument,
    list: &mut PdfObject,
    index: usize,
    object: i32,
) -> Result<()> {
    let len = list.len().map_err(engine_error)?;
    let index = index.min(len);
    let reference = || document.new_indirect(object, 0).map_err(engine_error);
    list.array_push(reference()?).map_err(engine_error)?;
    for at in (index + 1..=len).rev() {
        // A PDF `null` in the list comes back as no object (wish 192):
        // it moves along as a `null`, as the PDF standard allows one
        // there, so a form whose field list holds one still takes its
        // field back where it was (wish 196).
        let before = list
            .get_array(at as i32 - 1)
            .map_err(engine_error)?
            .unwrap_or_else(|| document.new_null());
        list.array_put(at as i32, before).map_err(engine_error)?;
    }
    list.array_put(index as i32, reference()?)
        .map_err(engine_error)
}

/// Puts back the form fields a page removal took off, where they were.
fn reattach_fields(document: &PdfDocument, fields: &[DetachedField]) -> Result<()> {
    if fields.is_empty() {
        return Ok(());
    }
    let catalog = document.catalog().map_err(engine_error)?;
    let Some(mut form) = catalog.get_dict("AcroForm").map_err(engine_error)? else {
        return Err(Error::Engine("the form is no longer there".into()));
    };
    for field in fields.iter().rev() {
        let mut list = match field.list {
            FieldList::Fields => array_in(document, &mut form, "Fields")?,
            FieldList::Calculation => array_in(document, &mut form, "CO")?,
            FieldList::Kids(parent) => {
                let mut parent = document.new_indirect(parent, 0).map_err(engine_error)?;
                array_in(document, &mut parent, "Kids")?
            }
        };
        insert_at(document, &mut list, field.index, field.object)?;
    }
    Ok(())
}

pub(crate) fn restore_page(
    document: &mut PdfDocument,
    at: usize,
    removed: &RemovedPage,
) -> Result<()> {
    if at > page_count(document)? {
        return Err(Error::PageOutOfRange(at));
    }
    put_back(document, &removed.kept)?;
    let reference = document
        .new_indirect(removed.object, 0)
        .map_err(engine_error)?;
    let is_page = reference
        .resolve()
        .ok()
        .flatten()
        .and_then(|page| page.get_dict("Type").ok().flatten())
        .and_then(|kind| kind.as_name().ok())
        .is_some_and(|name| name == b"Page");
    if !is_page {
        return Err(Error::Engine(
            "the removed page is no longer available and can’t be restored".into(),
        ));
    }
    keeping_labels(document, |document| {
        document
            .insert_page(at as i32, &reference)
            .map_err(engine_error)
    })?;
    reattach_fields(document, &removed.fields)
}

pub(crate) fn move_page(document: &mut PdfDocument, from: usize, to: usize) -> Result<()> {
    check_page(document, from)?;
    check_page(document, to)?;
    // Labels belong to positions, which a move does not change.
    let labels = page_labels(document)?;
    document.move_page(from, to).map_err(engine_error)?;
    set_page_labels(document, labels.as_deref())
}

pub(crate) fn insert_blank_page(document: &mut PdfDocument, at: usize, size: Size) -> Result<()> {
    if at > page_count(document)? {
        return Err(Error::PageOutOfRange(at));
    }
    keeping_labels(document, |document| {
        document
            .new_page_at(at as i32, MupdfSize::new(size.width, size.height))
            .map(drop)
            .map_err(engine_error)
    })
}

pub(crate) fn insert_document(
    document: &mut PdfDocument,
    at: usize,
    bytes: &[u8],
) -> Result<usize> {
    if at > page_count(document)? {
        return Err(Error::PageOutOfRange(at));
    }
    let source = PdfDocument::from_bytes(bytes).map_err(|error| Error::Open(error.to_string()))?;
    if source.needs_password().unwrap_or(false) {
        return Err(Error::PasswordProtected);
    }
    let count = page_count(&source)?;
    let inserted = keeping_labels(document, |document| {
        document
            .insert_pdf(
                &source,
                InsertPdfOptions {
                    source_pages: PageSelection::All,
                    target: InsertPosition::Before(at),
                    ..InsertPdfOptions::default()
                },
            )
            .map_err(engine_error)
    })?;
    let pairs: Vec<(usize, usize)> = (0..count).map(|page| (page, at + page)).collect();
    copy_annotations(document, &source, &pairs, &|_| true)?;
    Ok(inserted.page_count)
}

/// Whether a link goes to a place in its own document, which a copy of
/// the page elsewhere cannot keep.
fn is_internal_link(annot: &PdfObject) -> Result<bool> {
    if annot.get_dict("Dest").map_err(engine_error)?.is_some() {
        return Ok(true);
    }
    let action = annot.get_dict("A").map_err(engine_error)?;
    Ok(action
        .and_then(|action| name(&action, "S"))
        .is_none_or(|kind| kind != b"URI"))
}

/// Copies the entries of `source` into a new dictionary, leaving out
/// `skip`.
fn copy_dict(
    document: &PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    source: &PdfObject,
    skip: &[&[u8]],
) -> Result<PdfObject> {
    let mut dict = document.new_dict().map_err(engine_error)?;
    for (key, value) in dict_entries(source)? {
        // A `null` value is as good as no entry (wish 192).
        let Some(value) = value else {
            continue;
        };
        if skip.contains(&key.as_name().map_err(engine_error)?.as_slice()) {
            continue;
        }
        let value = map.graft_object(&value).map_err(engine_error)?;
        dict.dict_put(key, value).map_err(engine_error)?;
    }
    Ok(dict)
}

/// Copies a form field and the fields above it, once each, linking the
/// copies as parent and kid. Returns the copy's reference.
fn copy_field(
    document: &mut PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    field: &PdfObject,
    copies: &mut HashMap<i32, PdfObject>,
    roots: &mut Vec<PdfObject>,
) -> Result<PdfObject> {
    let number = field.as_indirect().map_err(engine_error)?;
    if let Some(copy) = copies.get(&number) {
        return copy.try_clone().map_err(engine_error);
    }
    let mut dict = copy_dict(document, map, field, &[b"Parent", b"Kids", b"P"])?;
    dict.dict_put("Kids", document.new_array().map_err(engine_error)?)
        .map_err(engine_error)?;
    let reference = document.add_object(&dict).map_err(engine_error)?;
    copies.insert(number, reference.try_clone().map_err(engine_error)?);
    attach_field(document, map, field, &reference, copies, roots)?;
    Ok(reference)
}

/// Makes the copy of `field` a kid of its parent's copy, or a top-level
/// field when it has no parent.
fn attach_field(
    document: &mut PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    field: &PdfObject,
    copy: &PdfObject,
    copies: &mut HashMap<i32, PdfObject>,
    roots: &mut Vec<PdfObject>,
) -> Result<()> {
    let parent = field
        .get_dict("Parent")
        .map_err(engine_error)?
        .filter(|parent| parent.is_indirect().unwrap_or(false));
    let Some(parent) = parent.filter(|_| copies.len() < 10_000) else {
        roots.push(copy.try_clone().map_err(engine_error)?);
        return Ok(());
    };
    let parent_copy = copy_field(document, map, &parent, copies, roots)?;
    let mut copy = copy.try_clone().map_err(engine_error)?;
    copy.dict_put("Parent", parent_copy.try_clone().map_err(engine_error)?)
        .map_err(engine_error)?;
    let mut kids = parent_copy
        .get_dict("Kids")
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine("a copied field has no kids".into()))?;
    kids.array_push(copy).map_err(engine_error)?;
    Ok(())
}

/// Copies the annotations of source pages onto the pages grafted from
/// them, which MuPDF leaves bare. Form fields come along with the fields
/// above them; links into the source document and popups are left behind.
fn copy_annotations(
    document: &mut PdfDocument,
    source: &PdfDocument,
    pairs: &[(usize, usize)],
    keep: &dyn Fn(&PdfObject) -> bool,
) -> Result<()> {
    let mut map = document.new_graft_map().map_err(engine_error)?;
    copy_annotations_mapped(document, &mut map, source, pairs, keep)
}

/// The same, through `map`, so what the annotations share with what was
/// copied through it before (a layer, say) leads to that one copy.
fn copy_annotations_mapped(
    document: &mut PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    source: &PdfDocument,
    pairs: &[(usize, usize)],
    keep: &dyn Fn(&PdfObject) -> bool,
) -> Result<()> {
    // Top-level fields, and the copies of every field by source number.
    let mut fields = Vec::new();
    let mut fields_copied = HashMap::new();
    for &(from, to) in pairs {
        let source_page = source.find_page(from as i32).map_err(engine_error)?;
        let Some(annots) = source_page.get_dict("Annots").map_err(engine_error)? else {
            continue;
        };
        if !annots.is_array().map_err(engine_error)? {
            continue;
        }
        let mut target_page = document.find_page(to as i32).map_err(engine_error)?;
        let mut copied = document.new_array().map_err(engine_error)?;
        for index in 0..annots.len().map_err(engine_error)? {
            let Some(annot) = annots.get_array(index as i32).map_err(engine_error)? else {
                continue;
            };
            if !annot.is_dict().map_err(engine_error)? {
                continue;
            }
            let subtype = name(&annot, "Subtype").unwrap_or_default();
            if subtype == b"Popup"
                || (subtype == b"Link" && is_internal_link(&annot)?)
                || !keep(&annot)
            {
                continue;
            }
            let mut dict = copy_dict(document, map, &annot, &[b"P", b"Parent", b"Popup", b"IRT"])?;
            dict.dict_put("P", target_page.try_clone().map_err(engine_error)?)
                .map_err(engine_error)?;
            let reference = document.add_object(&dict).map_err(engine_error)?;
            if subtype == b"Widget" {
                attach_field(
                    document,
                    map,
                    &annot,
                    &reference,
                    &mut fields_copied,
                    &mut fields,
                )?;
            }
            copied.array_push(reference).map_err(engine_error)?;
        }
        if copied.len().map_err(engine_error)? > 0 {
            target_page
                .dict_put("Annots", copied)
                .map_err(engine_error)?;
        }
    }
    if fields.is_empty() {
        return Ok(());
    }
    let mut catalog = document.catalog().map_err(engine_error)?;
    let mut form = match catalog.get_dict("AcroForm").map_err(engine_error)? {
        Some(form) => form,
        None => {
            let mut form = document.new_dict().map_err(engine_error)?;
            if let Some(source_form) = source
                .catalog()
                .and_then(|catalog| catalog.get_dict("AcroForm"))
                .map_err(engine_error)?
            {
                for key in ["DA", "DR", "NeedAppearances"] {
                    if let Some(value) = source_form.get_dict(key).map_err(engine_error)? {
                        let value = map.graft_object(&value).map_err(engine_error)?;
                        form.dict_put(key, value).map_err(engine_error)?;
                    }
                }
            }
            let form = document.add_object(&form).map_err(engine_error)?;
            catalog
                .dict_put("AcroForm", form.try_clone().map_err(engine_error)?)
                .map_err(engine_error)?;
            form
        }
    };
    let mut list = match form.get_dict("Fields").map_err(engine_error)? {
        Some(list) if list.is_array().map_err(engine_error)? => list,
        _ => {
            form.dict_put("Fields", document.new_array().map_err(engine_error)?)
                .map_err(engine_error)?;
            form.get_dict("Fields")
                .map_err(engine_error)?
                .ok_or_else(|| Error::Engine("could not add form fields".into()))?
        }
    };
    let renames = unique_field_names(&list, &fields)?;
    for mut field in fields {
        if let Some(name) = field_name(&field)
            && let Some(new) = renames.get(&name)
        {
            field
                .dict_put("T", document.new_string(new).map_err(engine_error)?)
                .map_err(engine_error)?;
        }
        list.array_push(field).map_err(engine_error)?;
    }
    Ok(())
}

/// A field's own (partial) name, as text.
fn field_name(field: &PdfObject) -> Option<String> {
    field.get_dict("T").ok()??.as_string().ok()
}

/// New names for copied top-level `fields` whose names the document's
/// `existing` fields already have (wish 174). Fields of the same name are
/// one field to Preview, Acrobat and other readers, which show one value in
/// all of them: a grade typed on one student's page would show on every
/// student's page once pages of one form are added to another. A copied
/// field so named becomes `name_2` (or the next number free); the name sits
/// on the top-level field, so the fields under it follow. Copied fields
/// sharing a name among themselves get the same new name, so what was one
/// field in their own document stays one. Its value and look are kept.
fn unique_field_names(
    existing: &PdfObject,
    fields: &[PdfObject],
) -> Result<HashMap<String, String>> {
    let mut taken = HashSet::new();
    for index in 0..existing.len().map_err(engine_error)? {
        if let Some(name) = existing
            .get_array(index as i32)
            .map_err(engine_error)?
            .as_ref()
            .and_then(field_name)
        {
            taken.insert(name);
        }
    }
    let copied: Vec<String> = fields.iter().filter_map(field_name).collect();
    let mut renames = HashMap::new();
    let clashing: Vec<&String> = copied.iter().filter(|name| taken.contains(*name)).collect();
    // A copied name that clashes with none keeps its name; no new name
    // may take it.
    taken.extend(copied.iter().cloned());
    for name in clashing {
        if renames.contains_key(name) {
            continue;
        }
        let new = (2..)
            .map(|number| format!("{name}_{number}"))
            .find(|candidate| !taken.contains(candidate))
            .expect("a free name");
        taken.insert(new.clone());
        renames.insert(name.clone(), new);
    }
    Ok(renames)
}

/// Options for a complete rewrite: nothing incremental, unused objects
/// dropped and duplicates merged.
fn rewrite_options() -> PdfWriteOptions {
    let mut options = PdfWriteOptions::default();
    options
        .set_incremental(false)
        .set_garbage_level(3)
        .set_compress(true)
        .set_compress_fonts(true)
        .set_compress_images(true)
        .set_encryption(Encryption::None);
    options
}

pub(crate) fn write(document: &PdfDocument, options: PdfWriteOptions) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    document
        .write_to_with_options(&mut bytes, options)
        .map_err(engine_error)?;
    Ok(bytes)
}

/// A copy ready for garbage collection. MuPDF drops unused objects
/// from the document it writes, and a page removed and kept for undo or
/// redo is one of them (wish 179): written from the document itself, it
/// could not come back, or another object could take its number. The copy
/// keeps the document's protection when `keep_protection`, opened with
/// `password`.
pub(crate) fn clean_copy(
    document: &PdfDocument,
    keep_protection: bool,
    password: Option<&str>,
) -> Result<PdfDocument> {
    let mut plain = PdfWriteOptions::default();
    plain.set_encryption(if keep_protection {
        Encryption::Keep
    } else {
        Encryption::None
    });
    let bytes = write(document, plain)?;
    let mut copy = PdfDocument::from_bytes(&bytes).map_err(engine_error)?;
    if copy.needs_password().map_err(engine_error)?
        && !copy
            .authenticate(password.unwrap_or(""))
            .map_err(engine_error)?
    {
        return Err(Error::Engine(
            "could not open a copy of the document to write it".into(),
        ));
    }
    drop_orphans(&copy)?;
    Ok(copy)
}

/// Every object reachable from the trailer of `document`, each once, with
/// its number, visited in turn by `visit`.
fn walk_objects(
    document: &PdfDocument,
    visit: impl FnMut(i32, &PdfObject) -> Result<()>,
) -> Result<()> {
    walk_kept_objects(document, |_| true, visit)
}

fn walk_kept_objects(
    document: &PdfDocument,
    follow: impl Fn(i32) -> bool,
    mut visit: impl FnMut(i32, &PdfObject) -> Result<()>,
) -> Result<()> {
    let mut seen = HashSet::new();
    let mut stack = vec![(0, document.trailer().map_err(engine_error)?)];
    while let Some((number, object)) = stack.pop() {
        if number > 0 {
            visit(number, &object)?;
        }
        let mut values = vec![object];
        while let Some(value) = values.pop() {
            if value.is_indirect().map_err(engine_error)? {
                let target = value.as_indirect().map_err(engine_error)?;
                if target > 0
                    && follow(target)
                    && seen.insert(target)
                    && let Some(resolved) = value.resolve().map_err(engine_error)?
                {
                    stack.push((target, resolved));
                }
            } else if value.is_array().map_err(engine_error)? {
                for index in 0..value.len().map_err(engine_error)? {
                    if let Some(item) = value.get_array(index as i32).map_err(engine_error)? {
                        values.push(item);
                    }
                }
            } else if value.is_dict().map_err(engine_error)? {
                values.extend(
                    dict_entries(&value)?
                        .into_iter()
                        .filter_map(|(_, value)| value),
                );
            }
        }
    }
    Ok(())
}

/// In `document`, a copy about to be written whole: pages no longer in its
/// page tree that something still leads to (a bookmark, a link, the tags
/// for accessibility, a form field's widget) and their widgets are cut
/// loose, and form fields only on them go (wish 179), so writing leaves
/// them all out. Older files that kept fields of removed pages are cleaned
/// the same way.
fn drop_orphans(document: &PdfDocument) -> Result<()> {
    let mut live_pages = HashSet::new();
    let mut live_widgets = HashSet::new();
    for index in 0..page_count(document)? {
        let page = document.find_page(index as i32).map_err(engine_error)?;
        live_pages.insert(page.as_indirect().unwrap_or(0));
        live_widgets.extend(page_widgets(&page)?);
    }
    let mut orphan_pages = HashSet::new();
    let mut widget_pages = Vec::new();
    walk_objects(document, |number, object| {
        if !live_pages.contains(&number)
            && object
                .get_dict("Type")
                .map_err(engine_error)?
                .and_then(|kind| kind.as_name().ok())
                .is_some_and(|name| name == b"Page")
        {
            orphan_pages.insert(number);
        }
        if is_widget(object)? && !live_widgets.contains(&number) {
            let page = object
                .get_dict("P")
                .map_err(engine_error)?
                .map_or(0, |page| page.as_indirect().unwrap_or(0));
            widget_pages.push((number, page));
        }
        Ok(())
    })?;
    if orphan_pages.is_empty() {
        return Ok(());
    }
    let mut orphans: HashSet<i32> = widget_pages
        .into_iter()
        .filter(|(_, page)| orphan_pages.contains(page))
        .map(|(widget, _)| widget)
        .collect();
    for &page in &orphan_pages {
        let page = document.new_indirect(page, 0).map_err(engine_error)?;
        orphans.extend(
            page_widgets(&page)?
                .into_iter()
                .filter(|widget| !live_widgets.contains(widget)),
        );
    }
    detach_fields(document, &orphans)?;
    orphans.extend(orphan_pages);
    // Whatever still leads to them lets go. Each is looked up again by
    // its number to change it: a handle kept from the walk can be one
    // MuPDF has since set aside, and a change to it would not be written.
    let mut holders = Vec::new();
    // A detached widget can still reach its parent through a deleted
    // page's outline. Cut only links from objects that will survive.
    // Rewriting a detached parent's Kids here would corrupt the copy
    // retained in memory for undo after saving.
    walk_kept_objects(
        document,
        |number| !orphans.contains(&number),
        |number, _| {
            holders.push(number);
            Ok(())
        },
    )?;
    for number in holders {
        if let Some(holder) = document
            .new_indirect(number, 0)
            .and_then(|reference| reference.resolve())
            .map_err(engine_error)?
        {
            cut_references(document, holder, &orphans, 0)?;
        }
    }
    cut_references(
        document,
        document.trailer().map_err(engine_error)?,
        &orphans,
        0,
    )?;
    Ok(())
}

/// Takes out of `value` (and the arrays and dictionaries written inside
/// it) every reference to an object in `orphans`.
fn cut_references(
    document: &PdfDocument,
    mut value: PdfObject,
    orphans: &HashSet<i32>,
    depth: u32,
) -> Result<()> {
    if depth > FIELD_DEPTH || value.is_indirect().map_err(engine_error)? {
        return Ok(());
    }
    let points_to_orphan = |item: &PdfObject| -> Result<bool> {
        Ok(item.is_indirect().map_err(engine_error)?
            && orphans.contains(&item.as_indirect().map_err(engine_error)?))
    };
    if value.is_array().map_err(engine_error)? {
        for index in 0..value.len().map_err(engine_error)? {
            let Some(item) = value.get_array(index as i32).map_err(engine_error)? else {
                continue;
            };
            if points_to_orphan(&item)? {
                value
                    .array_put(index as i32, document.new_null())
                    .map_err(engine_error)?;
            } else {
                cut_references(document, item, orphans, depth + 1)?;
            }
        }
    } else if value.is_dict().map_err(engine_error)? {
        let mut cut = Vec::new();
        let mut inner = Vec::new();
        for (key, item) in dict_entries(&value)? {
            let Some(item) = item else {
                continue;
            };
            if points_to_orphan(&item)? {
                cut.push(key.as_name().map_err(engine_error)?);
            } else {
                inner.push(item);
            }
        }
        for key in cut {
            value
                .dict_delete(String::from_utf8_lossy(&key).as_ref())
                .map_err(engine_error)?;
        }
        for item in inner {
            cut_references(document, item, orphans, depth + 1)?;
        }
    }
    Ok(())
}

/// The PDF `bytes` with only `pages`, from 0, in this order, a page as
/// often as it is named: the pages and copies of a printout.
pub fn select_pages(bytes: &[u8], pages: &[usize]) -> Result<Vec<u8>> {
    let document =
        PdfDocument::from_bytes(bytes).map_err(|error| Error::Open(error.to_string()))?;
    extract_pages(&document, pages)
}

/// The whole document as it is open, every edit included, as a new
/// document: everything its catalog and information dictionary reach is
/// copied across, with its pages, forms, layers and the settings for
/// which layers show; unprotected. `document` is only read.
pub(crate) fn copy_whole(document: &PdfDocument) -> Result<Vec<u8>> {
    let source = document.trailer().map_err(engine_error)?;
    let root = source
        .get_dict("Root")
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine("the document has no catalog".into()))?;
    let info = source.get_dict("Info").map_err(engine_error)?;
    let copy = PdfDocument::new();
    // One map for everything, so an object reached twice is copied once
    // and every reference to it (a layer named by a page and by the
    // layer settings, say) leads to that one copy.
    let mut map = copy.new_graft_map().map_err(engine_error)?;
    let root = map.graft_object(&root).map_err(engine_error)?;
    let info = info
        .map(|info| map.graft_object(&info))
        .transpose()
        .map_err(engine_error)?;
    drop(map);
    let mut trailer = copy.trailer().map_err(engine_error)?;
    trailer.dict_put("Root", root).map_err(engine_error)?;
    if let Some(info) = info {
        trailer.dict_put("Info", info).map_err(engine_error)?;
    }
    write(&copy, rewrite_options())
}

/// Whether the document has optional content, layers a viewer can show
/// or hide, with settings for which show.
pub(crate) fn has_layers(document: &PdfDocument) -> Result<bool> {
    Ok(document
        .catalog()
        .map_err(engine_error)?
        .get_dict("OCProperties")
        .map_err(engine_error)?
        .is_some())
}

/// What MuPDF copies of a page when it copies one into another
/// document: never anything that leads to other pages.
const PAGE_KEYS: [&str; 9] = [
    "Contents",
    "Resources",
    "MediaBox",
    "CropBox",
    "BleedBox",
    "TrimBox",
    "ArtBox",
    "Rotate",
    "UserUnit",
];

/// `pages` of a document with layers, in that order, a page as often as
/// it is named, copied as MuPDF copies pages but through one map, with
/// the layer settings through the same map: a layer a page or annotation
/// names is then the very layer the settings hide or show. MuPDF's own
/// page copying uses a map for each page, and leaves the settings behind,
/// so a layer hidden on screen would show.
fn extract_with_layers(document: &PdfDocument, pages: &[usize]) -> Result<Vec<u8>> {
    let mut extracted = PdfDocument::new();
    let mut map = extracted.new_graft_map().map_err(engine_error)?;
    for (to, &from) in pages.iter().enumerate() {
        let source = document.find_page(from as i32).map_err(engine_error)?;
        let mut page = extracted.new_dict().map_err(engine_error)?;
        page.dict_put("Type", PdfObject::new_name("Page").map_err(engine_error)?)
            .map_err(engine_error)?;
        for key in PAGE_KEYS {
            if let Some(value) = source.get_dict_inheritable(key).map_err(engine_error)? {
                page.dict_put(key, map.graft_object(&value).map_err(engine_error)?)
                    .map_err(engine_error)?;
            }
        }
        let page = extracted.add_object(&page).map_err(engine_error)?;
        extracted
            .insert_page(to as i32, &page)
            .map_err(engine_error)?;
    }
    if let Some(layers) = document
        .catalog()
        .map_err(engine_error)?
        .get_dict("OCProperties")
        .map_err(engine_error)?
    {
        let layers = map.graft_object(&layers).map_err(engine_error)?;
        extracted
            .catalog()
            .map_err(engine_error)?
            .dict_put("OCProperties", layers)
            .map_err(engine_error)?;
    }
    let pairs: Vec<(usize, usize)> = pages.iter().copied().zip(0..).collect();
    copy_annotations_mapped(&mut extracted, &mut map, document, &pairs, &|_| true)?;
    drop(map);
    write(&extracted, rewrite_options())
}

pub(crate) fn extract_pages(document: &PdfDocument, pages: &[usize]) -> Result<Vec<u8>> {
    if pages.is_empty() {
        return Err(Error::NoPages);
    }
    for page in pages {
        check_page(document, *page)?;
    }
    if has_layers(document)? {
        return extract_with_layers(document, pages);
    }
    let mut extracted = PdfDocument::new();
    extracted
        .insert_pdf(
            document,
            InsertPdfOptions {
                source_pages: PageSelection::Pages(pages.to_vec()),
                ..InsertPdfOptions::default()
            },
        )
        .map_err(engine_error)?;
    let pairs: Vec<(usize, usize)> = pages.iter().copied().zip(0..).collect();
    copy_annotations(&mut extracted, document, &pairs, &|_| true)?;
    write(&extracted, rewrite_options())
}

/// The id prev gives an annotation object: `/NM`, or its object number.
fn annotation_id(annot: &PdfObject) -> Option<String> {
    if let Some(name) = annot
        .get_dict("NM")
        .ok()
        .flatten()
        .and_then(|name| name.as_string().ok())
        .filter(|name| !name.is_empty())
    {
        return Some(name);
    }
    annot
        .as_indirect()
        .ok()
        .map(|number| format!("object-{number}"))
}

/// A one-page copy of `page` with the annotations `keep` accepts, and
/// with the page's own contents or without them.
pub(crate) fn page_copy(
    document: &PdfDocument,
    page: usize,
    keep: &dyn Fn(&PdfObject) -> bool,
    empty: bool,
) -> Result<PdfDocument> {
    let mut copy = PdfDocument::new();
    copy.insert_pdf(
        document,
        InsertPdfOptions {
            source_pages: PageSelection::Pages(vec![page]),
            ..InsertPdfOptions::default()
        },
    )
    .map_err(engine_error)?;
    if empty {
        let mut page_object = copy.find_page(0).map_err(engine_error)?;
        page_object.dict_delete("Contents").map_err(engine_error)?;
    }
    copy_annotations(&mut copy, document, &[(page, 0)], keep)?;
    Ok(copy)
}

/// Two copies of `page` for moving annotation `id` on screen: one with
/// every other annotation, to paint over where it was, and one with the
/// annotation alone on an empty page. The document is not changed.
pub(crate) fn lift(
    document: &PdfDocument,
    page: usize,
    id: &str,
) -> Result<(PdfDocument, PdfDocument)> {
    check_page(document, page)?;
    let without = page_copy(
        document,
        page,
        &|annot| annotation_id(annot).as_deref() != Some(id),
        false,
    )?;
    Ok((without, alone(document, page, id)?))
}

/// A copy of `page` with annotation `id` alone on an empty page. The
/// document is not changed.
pub(crate) fn alone(document: &PdfDocument, page: usize, id: &str) -> Result<PdfDocument> {
    check_page(document, page)?;
    page_copy(
        document,
        page,
        &|annot| annotation_id(annot).as_deref() == Some(id),
        true,
    )
}

/// A copy of `page` with its annotations and none of its own contents,
/// to draw the markup over something else.
pub(crate) fn annotations_alone(document: &PdfDocument, page: usize) -> Result<PdfDocument> {
    check_page(document, page)?;
    page_copy(document, page, &|_| true, true)
}

/// A PDF of one page of `size` points filled by `image`, for marking up
/// an image with the PDF tools.
pub fn image_document(image: &crate::engine::Bitmap, size: Size) -> Result<Vec<u8>> {
    image_page(image, size, (0.0, 0.0, size.width, size.height))
}

/// A PDF of one page of `size` points with `image` as large as fits,
/// centered, for adding an image to a document as a page.
pub fn image_page_document(image: &crate::engine::Bitmap, size: Size) -> Result<Vec<u8>> {
    let (width, height) = (image.width.max(1) as f32, image.height.max(1) as f32);
    let scale = (size.width / width).min(size.height / height);
    let (fitted_width, fitted_height) = (width * scale, height * scale);
    image_page(
        image,
        size,
        (
            (size.width - fitted_width) / 2.0,
            (size.height - fitted_height) / 2.0,
            fitted_width,
            fitted_height,
        ),
    )
}

/// A PDF of one page of `size` points with `image` drawn at `place`: its
/// left, bottom, width and height.
fn image_page(
    image: &crate::engine::Bitmap,
    size: Size,
    (left, bottom, width, height): (f32, f32, f32, f32),
) -> Result<Vec<u8>> {
    let mut document = PictureDocument::new();
    document.add(
        image,
        size,
        Rect::new(left, bottom, left + width, bottom + height),
    )?;
    document.finish()
}

/// A PDF made a page at a time, each page showing a picture, as a
/// printout of what is not a PDF.
pub struct PictureDocument {
    document: PdfDocument,
    pages: i32,
}

impl Default for PictureDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl PictureDocument {
    pub fn new() -> Self {
        Self {
            document: PdfDocument::new(),
            pages: 0,
        }
    }

    /// Adds a page of `size` points with `image` drawn in `place`, in
    /// points from the page's bottom left.
    pub fn add(&mut self, image: &crate::engine::Bitmap, size: Size, place: Rect) -> Result<()> {
        let document = &mut self.document;
        document
            .new_page(MupdfSize::new(size.width, size.height))
            .map_err(engine_error)?;
        let pixmap = crate::mupdf_annotations::rgba_pixmap(image)?;
        let image = mupdf::Image::from_pixmap(&pixmap).map_err(engine_error)?;
        let image = document.add_image(&image).map_err(engine_error)?;
        let mut xobjects = document.new_dict().map_err(engine_error)?;
        xobjects.dict_put("Im", image).map_err(engine_error)?;
        let mut resources = document.new_dict().map_err(engine_error)?;
        resources
            .dict_put("XObject", xobjects)
            .map_err(engine_error)?;
        let (width, height) = (place.x1 - place.x0, place.y1 - place.y0);
        let contents = format!(
            "q {width} 0 0 {height} {} {} cm /Im Do Q",
            place.x0, place.y0
        );
        let contents = Buffer::from_bytes(contents.as_bytes()).map_err(engine_error)?;
        let contents = document
            .add_stream(&contents, None, false)
            .map_err(engine_error)?;
        let mut page = document.find_page(self.pages).map_err(engine_error)?;
        page.dict_put("Resources", resources)
            .map_err(engine_error)?;
        page.dict_put("Contents", contents).map_err(engine_error)?;
        self.pages += 1;
        Ok(())
    }

    /// The pages added, as a PDF file's bytes.
    pub fn finish(self) -> Result<Vec<u8>> {
        let mut options = PdfWriteOptions::default();
        options.set_compress(true).set_compress_images(true);
        let mut bytes = Vec::new();
        self.document
            .write_to_with_options(&mut bytes, options)
            .map_err(engine_error)?;
        Ok(bytes)
    }
}

fn rect_entry(object: &PdfObject, key: &str) -> Result<Option<[f32; 4]>> {
    let Some(array) = object.get_dict(key).map_err(engine_error)? else {
        return Ok(None);
    };
    if !array.is_array().map_err(engine_error)? || array.len().map_err(engine_error)? != 4 {
        return Ok(None);
    }
    let mut values = [0.0; 4];
    for (index, value) in values.iter_mut().enumerate() {
        *value = array
            .get_array(index as i32)
            .map_err(engine_error)?
            .map_or(Ok(0.0), |number| number.as_float())
            .map_err(engine_error)?;
    }
    Ok(Some(values))
}

fn put_rect(
    document: &PdfDocument,
    object: &mut PdfObject,
    key: &str,
    rect: [f32; 4],
) -> Result<()> {
    let mut array = document.new_array().map_err(engine_error)?;
    for value in rect {
        array
            .array_push(document.new_real(value).map_err(engine_error)?)
            .map_err(engine_error)?;
    }
    object.dict_put(key, array).map_err(engine_error)
}

pub(crate) fn crop_page(document: &PdfDocument, page: usize, rect: Rect) -> Result<CropBox> {
    let index = check_page(document, page)?;
    let pdf_page = document.load_pdf_page(index).map_err(engine_error)?;
    let space = Space::of(&pdf_page)?;
    let inverse = pdf_page
        .ctm()
        .map_err(engine_error)?
        .invert()
        .ok_or_else(|| Error::Engine("page transform cannot be inverted".into()))?;
    let user = mupdf::Rect::new(
        rect.x0 + space.x0,
        rect.y0 + space.y0,
        rect.x1 + space.x0,
        rect.y1 + space.y0,
    )
    .transform(&inverse);
    let mut object = pdf_page.object();
    let before = CropBox(rect_entry(&object, "CropBox")?);
    let media = object
        .get_dict_inheritable("MediaBox")
        .ok()
        .flatten()
        .and_then(|media| {
            let value = |index| media.get_array(index).ok()??.as_float().ok();
            Some([value(0)?, value(1)?, value(2)?, value(3)?])
        })
        .map(|[a, b, c, d]| [a.min(c), b.min(d), a.max(c), b.max(d)]);
    let mut crop = [user.x0, user.y0, user.x1, user.y1];
    if let Some(media) = media {
        crop = [
            crop[0].max(media[0]),
            crop[1].max(media[1]),
            crop[2].min(media[2]),
            crop[3].min(media[3]),
        ];
    }
    if crop[2] - crop[0] < 1.0 || crop[3] - crop[1] < 1.0 {
        return Err(Error::CropOutsidePage);
    }
    put_rect(document, &mut object, "CropBox", crop)?;
    Ok(before)
}

pub(crate) fn set_crop_box(document: &PdfDocument, page: usize, crop: &CropBox) -> Result<CropBox> {
    let index = check_page(document, page)?;
    let mut object = document.find_page(index).map_err(engine_error)?;
    let before = CropBox(rect_entry(&object, "CropBox")?);
    match crop.0 {
        Some(rect) => put_rect(document, &mut object, "CropBox", rect)?,
        None => object.dict_delete("CropBox").map_err(engine_error)?,
    }
    Ok(before)
}

/// Text, images and drawings touching a mark are removed; the marks become
/// black boxes.
const REDACT: PdfRedactOptions = PdfRedactOptions {
    black_boxes: true,
    image_method: PdfRedactImageMethod::Pixels,
    line_art: PdfRedactLineArtMethod::RemoveIfCovered,
    text: PdfRedactTextMethod::Remove,
};

pub(crate) fn apply_redactions(document: &PdfDocument) -> Result<usize> {
    let mut applied = 0;
    for index in 0..page_count(document)? {
        let mut page = document.load_pdf_page(index as i32).map_err(engine_error)?;
        let marks = page
            .annotations()
            .filter(|annot| annot.r#type().ok() == Some(PdfAnnotationType::Redact))
            .count();
        if marks > 0 {
            page.redact_with_options(REDACT).map_err(engine_error)?;
            applied += marks;
        }
    }
    Ok(applied)
}

pub(crate) fn export(document: &PdfDocument, options: &ExportOptions) -> Result<Vec<u8>> {
    let mut write_options = rewrite_options();
    if let Some(password) = options
        .password
        .as_deref()
        .filter(|password| !password.is_empty())
    {
        write_options
            .set_encryption(Encryption::Aes256)
            .set_owner_password(password)
            .set_user_password(password)
            .set_permissions(Permission::all());
    }
    // Reducing and choosing pages work on a copy, so the open document
    // keeps its images and pages.
    let copy = match &options.pages {
        Some(pages) => Some(extract_pages(document, pages)?),
        None if options.reduce.is_some() || options.flatten => {
            let mut copy_options = PdfWriteOptions::default();
            copy_options.set_encryption(Encryption::None);
            Some(write(document, copy_options)?)
        }
        None => None,
    };
    let Some(copy) = copy else {
        return write(&clean_copy(document, false, None)?, write_options);
    };
    let mut copy = PdfDocument::from_bytes(&copy).map_err(engine_error)?;
    drop_orphans(&copy)?;
    if options.flatten {
        flatten(&mut copy)?;
    }
    if let Some(reduce) = options.reduce {
        reduce_images(&copy, reduce)?;
    }
    write(&copy, write_options)
}

/// Draws every annotation and form field into its page's content and
/// removes it, after taking out redaction marks not yet applied.
fn flatten(document: &mut PdfDocument) -> Result<()> {
    for index in 0..page_count(document)? {
        let mut page = document.load_pdf_page(index as i32).map_err(engine_error)?;
        let marks: Vec<_> = page
            .annotations()
            .filter(|annot| annot.r#type().ok() == Some(PdfAnnotationType::Redact))
            .collect();
        for mark in marks {
            page.delete_annotation(mark).map_err(engine_error)?;
        }
    }
    document.bake(true, true).map_err(engine_error)?;
    // The fields are drawn now; the form would only list empty entries.
    let mut catalog = document.catalog().map_err(engine_error)?;
    catalog.dict_delete("AcroForm").map_err(engine_error)
}

fn name(object: &PdfObject, key: &str) -> Option<Vec<u8>> {
    let value = object.get_dict(key).ok()??;
    if value.is_name().ok()? {
        return value.as_name().ok();
    }
    // A filter array with one entry.
    if value.is_array().ok()? && value.len().ok()? == 1 {
        return value.get_array(0).ok()??.as_name().ok();
    }
    None
}

/// Color components of an image's color space, for the ones prev can
/// write as JPEG: gray and RGB, device or ICC based.
fn components(image: &PdfObject) -> Option<u8> {
    let space = image.get_dict("ColorSpace").ok()??;
    if space.is_name().ok()? {
        return match space.as_name().ok()?.as_slice() {
            b"DeviceGray" | b"G" => Some(1),
            b"DeviceRGB" | b"RGB" => Some(3),
            _ => None,
        };
    }
    if space.is_array().ok()? && space.len().ok()? == 2 {
        let family = space.get_array(0).ok()??.as_name().ok()?;
        let stream = space.get_array(1).ok()??;
        if family == b"ICCBased" {
            return match stream.get_dict("N").ok()??.as_int().ok()? {
                1 => Some(1),
                3 => Some(3),
                _ => None,
            };
        }
    }
    None
}

/// The image's pixels, 8 bits per component, when prev can recompress it.
fn image_pixels(image: &PdfObject, width: u32, height: u32, components: u8) -> Option<Vec<u8>> {
    let bits = image.get_dict("BitsPerComponent").ok()??.as_int().ok()?;
    if bits != 8 {
        return None;
    }
    let length = width as usize * height as usize * components as usize;
    match name(image, "Filter").as_deref() {
        Some(b"DCTDecode") => {
            let raw = image.read_raw_stream().ok()?;
            let decoded =
                image::load_from_memory_with_format(&raw, image::ImageFormat::Jpeg).ok()?;
            let pixels = match components {
                1 => decoded.into_luma8().into_raw(),
                _ => decoded.into_rgb8().into_raw(),
            };
            (pixels.len() == length).then_some(pixels)
        }
        Some(b"FlateDecode") | None => {
            let pixels = image.read_stream().ok()?;
            (pixels.len() >= length).then(|| pixels[..length].to_vec())
        }
        _ => None,
    }
}

/// Makes one image smaller, in place, so every page using it gains.
/// Returns whether it changed.
fn reduce_image(image: &mut PdfObject, max_side: f32, quality: u8) -> Result<bool> {
    let int = |key: &str| {
        image
            .get_dict(key)
            .ok()
            .flatten()
            .and_then(|value| value.as_int().ok())
    };
    let (Some(width), Some(height)) = (int("Width"), int("Height")) else {
        return Ok(false);
    };
    let (width, height) = (width.max(0) as u32, height.max(0) as u32);
    // Stencil masks, color key masks and decode arrays do not survive
    // JPEG; small images gain nothing.
    let unsuitable = image
        .get_dict("ImageMask")
        .ok()
        .flatten()
        .is_some_and(|mask| mask.as_bool().unwrap_or(false))
        || image
            .get_dict("Mask")
            .ok()
            .flatten()
            .is_some_and(|mask| mask.is_array().unwrap_or(false))
        || image.get_dict("Decode").ok().flatten().is_some()
        || (width as u64 * height as u64) < 64 * 64;
    let Some(components) = components(image).filter(|_| !unsuitable) else {
        return Ok(false);
    };
    let is_jpeg = name(image, "Filter").as_deref() == Some(b"DCTDecode");
    let scale = (max_side / width.max(height) as f32).min(1.0);
    if is_jpeg && scale > 0.9 {
        return Ok(false);
    }
    let Some(pixels) = image_pixels(image, width, height, components) else {
        return Ok(false);
    };
    let new_width = ((width as f32 * scale).round() as u32).max(1);
    let new_height = ((height as f32 * scale).round() as u32).max(1);
    let filter = image::imageops::FilterType::Triangle;
    let (pixels, color) = if components == 1 {
        let gray = image::GrayImage::from_raw(width, height, pixels)
            .ok_or_else(|| Error::Engine("image size mismatch".into()))?;
        let gray = if scale < 1.0 {
            image::imageops::resize(&gray, new_width, new_height, filter)
        } else {
            gray
        };
        (gray.into_raw(), image::ExtendedColorType::L8)
    } else {
        let rgb = image::RgbImage::from_raw(width, height, pixels)
            .ok_or_else(|| Error::Engine("image size mismatch".into()))?;
        let rgb = if scale < 1.0 {
            image::imageops::resize(&rgb, new_width, new_height, filter)
        } else {
            rgb
        };
        (rgb.into_raw(), image::ExtendedColorType::Rgb8)
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality.clamp(1, 100))
        .encode(&pixels, new_width, new_height, color)
        .map_err(|error| Error::Engine(error.to_string()))?;
    let before = image.read_raw_stream().map_or(usize::MAX, |raw| raw.len());
    if jpeg.len() as f32 > before as f32 * 0.9 {
        return Ok(false);
    }
    image
        .write_raw_stream_buffer(&Buffer::from_bytes(&jpeg).map_err(engine_error)?)
        .map_err(engine_error)?;
    let document = image
        .document()
        .ok_or_else(|| Error::Engine("image has no document".into()))?;
    image
        .dict_put(
            "Filter",
            document.new_name("DCTDecode").map_err(engine_error)?,
        )
        .map_err(engine_error)?;
    image.dict_delete("DecodeParms").map_err(engine_error)?;
    for (key, value) in [("Width", new_width), ("Height", new_height)] {
        image
            .dict_put(key, document.new_int(value as i32).map_err(engine_error)?)
            .map_err(engine_error)?;
    }
    image
        .dict_put(
            "BitsPerComponent",
            document.new_int(8).map_err(engine_error)?,
        )
        .map_err(engine_error)?;
    Ok(true)
}

/// Downsamples and recompresses the images on every page. An image's
/// size limit comes from the largest page using it: its longer side may
/// have `dpi` pixels per inch of the page's longer side.
pub(crate) fn reduce_images(document: &PdfDocument, reduce: Reduce) -> Result<usize> {
    let mut seen = HashSet::new();
    let mut reduced = 0;
    for index in 0..page_count(document)? {
        let page = document.load_pdf_page(index as i32).map_err(engine_error)?;
        let bounds = page.bounds().map_err(engine_error)?;
        let max_side = bounds.width().max(bounds.height()) / 72.0 * reduce.dpi;
        for info in page.images().map_err(engine_error)? {
            if !seen.insert(info.xref) {
                continue;
            }
            // The reference, so stream writes find the object's number.
            let mut image = document.new_indirect(info.xref, 0).map_err(engine_error)?;
            if reduce_image(&mut image, max_side, reduce.quality)? {
                reduced += 1;
            }
        }
    }
    Ok(reduced)
}
