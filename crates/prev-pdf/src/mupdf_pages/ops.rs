use super::*;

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
///. A `null` value means the same as no entry.
pub(super) fn dict_entries(object: &PdfObject) -> Result<Vec<(PdfObject, Option<PdfObject>)>> {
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
/// put back since. Kept in memory only.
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
///. Returns what is still left out.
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
pub(super) const FIELD_DEPTH: u32 = 32;

/// Whether `object` is a form field's widget, the box drawn on a page.
pub(super) fn is_widget(object: &PdfObject) -> Result<bool> {
    Ok(object
        .get_dict("Subtype")
        .map_err(engine_error)?
        .and_then(|kind| kind.as_name().ok().map(|name| name == b"Widget"))
        .unwrap_or(false))
}

/// /P is optional. With no page link, consult the pages' annotation lists.
pub(crate) fn widget_pages(document: &PdfDocument, widgets: &[PdfObject]) -> Result<Vec<usize>> {
    if widgets.len() < 2 {
        return Ok(Vec::new());
    }
    let mut pages = Vec::new();
    for widget in widgets {
        let page = widget
            .get_dict("P")
            .map_err(engine_error)?
            .and_then(|p| document.lookup_page_number(&p).ok())
            .and_then(|n| usize::try_from(n).ok());
        let Some(page) = page else {
            let ids = widgets
                .iter()
                .filter_map(|w| w.as_indirect().ok())
                .collect();
            pages.clear();
            for i in 0..page_count(document)? {
                let p = document.find_page(i as i32).map_err(engine_error)?;
                if !page_widgets(&p)?.is_disjoint(&ids) {
                    pages.push(i);
                }
            }
            return Ok(pages);
        };
        pages.push(page);
    }
    pages.sort_unstable();
    pages.dedup();
    Ok(pages)
}

/// The object numbers of the widgets on `page`.
pub(super) fn page_widgets(page: &PdfObject) -> Result<HashSet<i32>> {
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

/// After a page with the widgets `removed` has gone: takes off
/// the form every field whose widgets were all on it, and those fields'
/// places in the calculation order, so nothing in the document leads to
/// them any more and a whole-file save leaves them out; a field with
/// widgets on other pages too stays, losing only the removed page's
/// widget. Says what it took, to put back.
pub(super) fn detach_fields(
    document: &PdfDocument,
    removed: &HashSet<i32>,
) -> Result<Vec<DetachedField>> {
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
        // A PDF `null` in the list comes back as no object:
        // it moves along as a `null`, as the PDF standard allows one
        // there, so a form whose field list holds one still takes its
        // field back where it was.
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
