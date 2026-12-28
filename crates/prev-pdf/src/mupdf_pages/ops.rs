use super::removed::{all_fields, is_whole, note_page, undo_cuts};
use super::*;

pub(crate) fn rotate_page(document: &PdfDocument, page: usize, quarter_turns: i32) -> Result<()> {
    let index = check_page(document, page)?;
    let mut pdf_page = document.load_pdf_page(index)?;
    let rotation = pdf_page.rotation()?;
    let turned = (rotation + quarter_turns * 90).rem_euclid(360);
    pdf_page.set_rotation(turned).map_err(Error::from)
}

/// Before pages are added, moved or taken out.
pub(crate) fn check_page_list(document: &PdfDocument) -> Result<()> {
    if document.lists_pages_twice()? {
        return Err(Error::PagesListedTwice);
    }
    Ok(())
}

pub(crate) fn remove_page(
    document: &mut PdfDocument,
    page: usize,
    streams: &mut KeptStreams,
) -> Result<RemovedPage> {
    let index = check_page(document, page)?;
    let mut reference = document.find_page(index)?;
    let object = reference.as_indirect()?;
    if object <= 0 {
        return Err(Error::Engine("the page is not an indirect object".into()));
    }
    name_page(&mut reference)?;
    let (mut gone, spare) = note_page(&reference)?;
    let widgets = page_widgets(&reference)?;
    let labels = page_labels(document)?;
    keeping_labels(document, |document| {
        document.delete_page(index).map_err(Error::from)
    })?;
    let fields = detach_fields(document, &widgets)?;
    let roots = std::iter::once(object).chain(fields.iter().map(|field| field.object));
    let kept = keep_objects(document, roots, object, &spare, streams)?;
    gone.fields = all_fields(document, &fields)?;
    Ok(RemovedPage {
        object,
        fields,
        kept,
        labels,
        gone,
    })
}

/// At most this many objects are kept for one removed page.
const KEEP_LIMIT: usize = 50_000;

/// Whether `object` is a page or a node of the page tree.
pub(super) fn is_page_node(object: &PdfObject) -> Result<bool> {
    Ok(object
        .get_dict("Type")?
        .and_then(|kind| kind.as_name().ok())
        .is_some_and(|name| name == b"Page" || name == b"Pages"))
}

/// Writes `object` as PDF text into `out`, every string in hex and every
/// name with odd bytes escaped, so the text is plain ASCII and reads back
/// exactly; the numbers of the objects it refers to go in `refs`, but for
/// those behind `Parent` and `P`, which lead out of a page's own objects.
pub(super) fn write_pdf_text(
    object: &PdfObject,
    out: &mut String,
    refs: &mut Vec<i32>,
    follow: bool,
) -> Result<()> {
    use std::fmt::Write as _;
    if object.is_indirect()? {
        let number = object.as_indirect()?;
        let _ = write!(out, "{number} 0 R");
        if follow {
            refs.push(number);
        }
    } else if object.is_null()? {
        out.push_str("null");
    } else if object.is_bool()? {
        out.push_str(if object.as_bool()? { "true" } else { "false" });
    } else if object.is_int()? {
        let _ = write!(out, "{}", object.as_int()?);
    } else if object.is_real()? {
        let number = object.as_float()?;
        if !number.is_finite() {
            return Err(Error::Engine("Invalid number in a PDF object.".into()));
        }
        let _ = write!(out, "{number}");
    } else if object.is_name()? {
        write_name(&object.as_name()?, out);
    } else if object.is_string()? {
        out.push('<');
        for byte in object.as_bytes()? {
            let _ = write!(out, "{byte:02X}");
        }
        out.push('>');
    } else if object.is_array()? {
        out.push('[');
        for index in 0..object.len()? {
            if let Some(item) = object.get_array(index as i32)? {
                write_pdf_text(&item, out, refs, follow)?;
            } else {
                out.push_str("null");
            }
            out.push(' ');
        }
        out.push(']');
    } else if object.is_dict()? {
        out.push_str("<<");
        for (key, value) in dict_entries(object)? {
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
/// `None` for a PDF `null`. A file MuPDF has written whole has such values
/// wherever the original pointed at an object it lacked, as the
/// accessibility tags of PDFs made on an iPad do (`/ParentTree 51 0 R` with
/// no object 51), and saving it must go on. A `null` value means
/// the same as no entry.
pub(super) fn dict_entries(object: &PdfObject) -> Result<Vec<(Vec<u8>, Option<PdfObject>)>> {
    let mut entries = Vec::new();
    for index in 0..object.dict_len()? {
        let index = index as i32;
        let Some(key) = object.get_dict_key(index)? else {
            continue;
        };
        let value = object.get_dict_val(index)?;
        entries.push((key.as_name()?, value));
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

/// The bytes of streams kept for undo, each held once however many removed
/// pages use it: the pages of a book share its fonts.
#[derive(Default)]
pub(crate) struct KeptStreams(HashMap<i32, Weak<Vec<u8>>>);

impl KeptStreams {
    fn hold(&mut self, number: i32, bytes: Vec<u8>) -> Arc<Vec<u8>> {
        let held = self.0.get(&number).and_then(Weak::upgrade);
        if let Some(held) = held.filter(|held| **held == bytes) {
            return held;
        }
        let bytes = Arc::new(bytes);
        self.0.insert(number, Arc::downgrade(&bytes));
        bytes
    }
}

/// Object `number`, which is `object` now, to keep for undo, and the
/// numbers of those it leads to.
fn keep_object(
    document: &PdfDocument,
    number: i32,
    object: &PdfObject,
    streams: &mut KeptStreams,
) -> Result<(KeptObject, Vec<i32>)> {
    let mut text = String::new();
    let mut refs = Vec::new();
    write_pdf_text(object, &mut text, &mut refs, true)?;
    let reference = document.new_indirect(number, 0)?;
    let stream = if reference.is_stream()? {
        Some(streams.hold(number, reference.read_raw_stream()?))
    } else {
        None
    };
    let kept = KeptObject {
        number,
        text,
        stream,
    };
    Ok((kept, refs))
}

/// The objects of removed page `page` and of the fields taken off with it
/// (`roots`), and those they lead to, as they are now: not other pages, the
/// page tree, or what a field's parent or a widget's page leads to, which
/// stay in the document, nor `spare`, which only other pages use. Kept in memory
/// only, for undo.
fn keep_objects(
    document: &PdfDocument,
    roots: impl IntoIterator<Item = i32>,
    page: i32,
    spare: &HashSet<i32>,
    streams: &mut KeptStreams,
) -> Result<KeptObjects> {
    let mut stack: Vec<i32> = roots.into_iter().collect();
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    while let Some(number) = stack.pop() {
        if number <= 0
            || spare.contains(&number)
            || !seen.insert(number)
            || kept.len() >= KEEP_LIMIT
        {
            continue;
        }
        let Some(object) = document.new_indirect(number, 0)?.resolve()? else {
            continue;
        };
        if object.is_null()? || number != page && is_page_node(&object)? {
            continue;
        }
        let (object, refs) = keep_object(document, number, &object, streams)?;
        kept.push(object);
        stack.extend(refs);
    }
    Ok(KeptObjects(Arc::new(kept), Arc::default(), Arc::default()))
}

/// Puts back, under their own numbers, the kept objects a save has left
/// out of the document; those still in it are left as they are.
pub(crate) fn put_back(document: &mut PdfDocument, kept: &KeptObjects) -> Result<()> {
    for object in kept.0.iter() {
        if present(document, object.number)? {
            continue;
        }
        let mut reference = document.new_indirect(object.number, 0)?;
        while document.xref_len()? <= object.number as usize {
            document.create_object()?;
        }
        let value = document.new_object_from_str(&object.text)?;
        reference.write_object(&value)?;
        if let Some(bytes) = &object.stream {
            reference.write_raw_stream_buffer(&Buffer::from_bytes(bytes)?)?;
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
/// put back since, its `cuts`, and the pages in `gone` that stay deleted. Kept
/// in memory only.
pub(crate) fn left_out(
    document: &PdfDocument,
    reachable: &HashSet<i32>,
    mut cuts: Vec<Cut>,
    gone: &[Gone],
    carried: Option<&KeptObjects>,
    streams: &mut KeptStreams,
) -> Result<Option<KeptObjects>> {
    let mut kept = Vec::new();
    let mut remaining = LEFT_OUT_LIMIT;
    let mut fits = |object: &KeptObject| {
        let bytes = object
            .text
            .len()
            .saturating_add(object.stream.as_ref().map_or(0, |s| s.len()));
        if bytes > remaining {
            return false;
        }
        remaining -= bytes;
        true
    };
    let mut gone = gone.to_vec();
    let mut numbers = HashSet::new();
    for number in 1..document.xref_len()? as i32 {
        if reachable.contains(&number) {
            continue;
        }
        let Some(object) = document.new_indirect(number, 0)?.resolve()? else {
            continue;
        };
        if object.is_null()? {
            continue;
        }
        let (object, _) = keep_object(document, number, &object, streams)?;
        if !fits(&object) {
            break;
        }
        numbers.insert(number);
        kept.push(object);
    }
    if let Some(carried) = carried {
        for object in carried.0.iter() {
            if !present(document, object.number)? && numbers.insert(object.number) && fits(object) {
                kept.push(object.clone());
            }
        }
        cuts.extend(carried.1.iter().cloned());
        gone.extend(carried.2.iter().cloned());
    }
    gone.retain(|gone| !reachable.contains(&gone.page));
    let any = !kept.is_empty() || !cuts.is_empty() || !gone.is_empty();
    Ok(any.then(|| KeptObjects(Arc::new(kept), Arc::new(cuts), Arc::new(gone))))
}

/// Keeps the numbers of `kept` from going to new objects in `document`,
/// read back from a save that left them out, so putting them back later
/// cannot clash with an annotation added meanwhile.
pub(crate) fn reserve(document: &mut PdfDocument, kept: &KeptObjects) -> Result<()> {
    let pages = kept
        .2
        .iter()
        .flat_map(|gone| gone.fields.iter().chain([&gone.page]));
    let kept = kept.0.iter().map(|object| object.number);
    let highest = kept.chain(pages.copied()).max().unwrap_or(0);
    while document.xref_len()? <= highest as usize {
        document.create_object()?;
    }
    Ok(())
}

/// Puts back, of what a save left out (`kept`, see [`left_out`]), only
/// the objects `roots` lead to that the document no longer has: a note an
/// undo brings back and what it uses, such as its look and its pop-up.
/// Nothing else comes back, such as a page's text a redaction removed,
/// which a signed form's next save would otherwise append to the file
///. What the save cut to leave them out is put back with them.
/// Returns what is still left out.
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
    let chosen = KeptObjects(Arc::new(chosen), Arc::default(), Arc::default());
    put_back(document, &chosen)?;
    let mut rest = Vec::new();
    for object in kept.0.iter() {
        if !present(document, object.number)? {
            rest.push(object.clone());
        }
    }
    let cuts = undo_cuts(document, &kept.1)?;
    Ok(KeptObjects(Arc::new(rest), Arc::new(cuts), kept.2.clone()))
}

/// Whether `document` has an object numbered `number`.
pub(crate) fn present(document: &PdfDocument, number: i32) -> Result<bool> {
    Ok(document
        .new_indirect(number, 0)
        .and_then(|reference| reference.resolve())?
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
    let root = document.trailer()?.get_dict("Root")?;
    let Some(root) = root else {
        return Ok(false);
    };
    if root.get_dict("Perms")?.is_some() {
        return Ok(true);
    }
    let Some(form) = root.get_dict("AcroForm")? else {
        return Ok(false);
    };
    let flags = form
        .get_dict("SigFlags")?
        .and_then(|flags| flags.as_int().ok())
        .unwrap_or(0);
    if flags & 1 != 0 {
        return Ok(true);
    }
    let Some(fields) = form.get_dict("Fields")? else {
        return Ok(false);
    };
    let mut stack: Vec<PdfObject> = (0..fields.len()?)
        .filter_map(|index| fields.get_array(index as i32).ok().flatten())
        .collect();
    // Each field once: a form may hold itself, or one field in many places.
    let mut seen = HashSet::new();
    while let Some(field) = stack.pop() {
        if field.as_indirect().is_ok_and(|n| n > 0 && !seen.insert(n)) {
            continue;
        }
        let signature = field
            .get_dict_inheritable("FT")
            .ok()
            .flatten()
            .and_then(|kind| kind.as_name().ok())
            .is_some_and(|kind| kind == b"Sig");
        if signature && field.get_dict("V")?.is_some() {
            return Ok(true);
        }
        if let Some(kids) = field.get_dict("Kids")? {
            for index in 0..kids.len()? {
                if let Some(kid) = kids.get_array(index as i32)? {
                    stack.push(kid);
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
        .get_dict("Subtype")?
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
            .get_dict("P")?
            .and_then(|p| document.lookup_page_number(&p).ok())
            .and_then(|n| usize::try_from(n).ok());
        let Some(page) = page else {
            let ids = widgets
                .iter()
                .filter_map(|w| w.as_indirect().ok())
                .collect();
            pages.clear();
            for i in 0..page_count(document)? {
                let p = document.find_page(i as i32)?;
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
    let Some(annots) = page.get_dict("Annots")? else {
        return Ok(widgets);
    };
    if !annots.is_array()? {
        return Ok(widgets);
    }
    for index in 0..annots.len()? {
        if let Some(annot) = annots.get_array(index as i32)?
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
/// (`live`), and whether it has one on the page just removed. Those in
/// `seen` have been counted.
fn widgets_of(
    node: &PdfObject,
    live: &HashSet<i32>,
    removed: &HashSet<i32>,
    seen: &mut HashSet<i32>,
    depth: u32,
) -> Result<(bool, bool)> {
    // Too deep to tell: it counts as still shown, so it stays.
    if depth > FIELD_DEPTH {
        return Ok((true, false));
    }
    let mut found = (false, false);
    let number = node.as_indirect().unwrap_or(0);
    if number > 0 && !seen.insert(number) {
        return Ok(found);
    }
    if is_widget(node)? {
        if number > 0 {
            found.0 |= live.contains(&number);
            found.1 |= removed.contains(&number);
        } else {
            found.0 = true;
        }
    }
    if let Some(kids) = node.get_dict("Kids")?
        && kids.is_array()?
    {
        for index in 0..kids.len()? {
            if let Some(kid) = kids.get_array(index as i32)? {
                let (on_live, on_removed) = widgets_of(&kid, live, removed, seen, depth + 1)?;
                found.0 |= on_live;
                found.1 |= on_removed;
            }
        }
    }
    Ok(found)
}

/// Takes off `list` (owned by `owner`) every field whose widgets were all
/// on the page just removed, and follows the fields that also have
/// widgets elsewhere down to theirs, those in `seen` only once. What is
/// taken off goes in `out`.
fn prune_fields(
    list: &mut PdfObject,
    owner: FieldList,
    live: &HashSet<i32>,
    removed: &HashSet<i32>,
    out: &mut Vec<DetachedField>,
    seen: &mut HashSet<i32>,
    depth: u32,
) -> Result<()> {
    let mut index = 0;
    while index < list.len()? {
        let Some(item) = list.get_array(index as i32)? else {
            index += 1;
            continue;
        };
        let object = item.as_indirect().unwrap_or(0);
        let (on_live, on_removed) = widgets_of(&item, live, removed, &mut HashSet::new(), depth)?;
        if on_removed && !on_live && object > 0 {
            list.array_delete(index as i32)?;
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
            && seen.insert(object)
            && let Some(mut kids) = item.get_dict("Kids")?
            && kids.is_array()?
        {
            prune_fields(
                &mut kids,
                FieldList::Kids(object),
                live,
                removed,
                out,
                seen,
                depth + 1,
            )?;
        }
        index += 1;
    }
    Ok(())
}

/// The object numbers of `node` and every field and widget under it.
pub(super) fn field_subtree(node: &PdfObject, out: &mut HashSet<i32>, depth: u32) -> Result<()> {
    let number = node.as_indirect().unwrap_or(0);
    if number > 0 && !out.insert(number) || depth > FIELD_DEPTH {
        return Ok(());
    }
    if let Some(kids) = node.get_dict("Kids")?
        && kids.is_array()?
    {
        for index in 0..kids.len()? {
            if let Some(kid) = kids.get_array(index as i32)? {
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
    let catalog = document.catalog()?;
    let Some(form) = catalog.get_dict("AcroForm")? else {
        return Ok(out);
    };
    let mut live = HashSet::new();
    for index in 0..page_count(document)? {
        let page = document.find_page(index as i32)?;
        live.extend(page_widgets(&page)?);
    }
    if let Some(mut fields) = form.get_dict("Fields")?
        && fields.is_array()?
    {
        prune_fields(
            &mut fields,
            FieldList::Fields,
            &live,
            removed,
            &mut out,
            &mut HashSet::new(),
            0,
        )?;
    }
    if out.is_empty() {
        return Ok(out);
    }
    if let Some(mut order) = form.get_dict("CO")?
        && order.is_array()?
    {
        let mut gone = HashSet::new();
        for field in &out {
            let node = document.new_indirect(field.object, 0)?;
            field_subtree(&node, &mut gone, 0)?;
        }
        let mut index = 0;
        while index < order.len()? {
            let object = order
                .get_array(index as i32)?
                .map_or(0, |entry| entry.as_indirect().unwrap_or(0));
            if object > 0 && gone.contains(&object) {
                order.array_delete(index as i32)?;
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
pub(crate) fn array_in(
    document: &PdfDocument,
    owner: &mut PdfObject,
    key: &str,
) -> Result<PdfObject> {
    if let Some(list) = owner.get_dict(key)?
        && list.is_array()?
    {
        return Ok(list);
    }
    owner.dict_put(key, document.new_array()?)?;
    owner
        .get_dict(key)?
        .ok_or_else(|| Error::Engine(format!("could not add {key}")))
}

/// Puts object `object` into `list` at `index` (or at its end).
pub(crate) fn insert_at(
    document: &PdfDocument,
    list: &mut PdfObject,
    index: usize,
    object: i32,
) -> Result<()> {
    let len = list.len()?;
    let index = index.min(len);
    let reference = || document.new_indirect(object, 0).map_err(Error::from);
    list.array_push(reference()?)?;
    for at in (index + 1..=len).rev() {
        // A PDF `null` in the list comes back as no object:
        // it moves along as a `null`, as the PDF standard allows one
        // there, so a form whose field list holds one still takes its
        // field back where it was.
        let before = list
            .get_array(at as i32 - 1)?
            .unwrap_or_else(|| document.new_null());
        list.array_put(at as i32, before)?;
    }
    list.array_put(index as i32, reference()?)
        .map_err(Error::from)
}

/// Puts back the form fields a page removal took off, where they were.
fn reattach_fields(document: &PdfDocument, fields: &[DetachedField]) -> Result<()> {
    if fields.is_empty() {
        return Ok(());
    }
    let catalog = document.catalog()?;
    let Some(mut form) = catalog.get_dict("AcroForm")? else {
        return Err(Error::Engine("the form is no longer there".into()));
    };
    for field in fields.iter().rev() {
        let mut list = match field.list {
            FieldList::Fields => array_in(document, &mut form, "Fields")?,
            FieldList::Calculation => array_in(document, &mut form, "CO")?,
            FieldList::Kids(parent) => {
                let mut parent = document.new_indirect(parent, 0)?;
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
    check_page_list(document)?;
    let reference = document.new_indirect(removed.object, 0)?;
    let is_page = reference
        .resolve()
        .ok()
        .flatten()
        .and_then(|page| page.get_dict("Type").ok().flatten())
        .and_then(|kind| kind.as_name().ok())
        .is_some_and(|name| name == b"Page");
    if !is_page || !is_whole(document, &removed.gone, &removed.kept)? {
        return Err(Error::Engine(
            "the removed page is no longer available and can’t be restored".into(),
        ));
    }
    document.insert_page(at as i32, &reference)?;
    set_page_labels(document, removed.labels.as_deref())?;
    reattach_fields(document, &removed.fields)
}

pub(crate) fn move_page(document: &mut PdfDocument, from: usize, to: usize) -> Result<()> {
    check_page(document, from)?;
    check_page(document, to)?;
    check_page_list(document)?;
    // Labels belong to positions, which a move does not change.
    let labels = page_labels(document)?;
    document.move_page(from, to)?;
    set_page_labels(document, labels.as_deref())
}

pub(crate) fn insert_blank_page(document: &mut PdfDocument, at: usize, size: Size) -> Result<()> {
    if at > page_count(document)? {
        return Err(Error::PageOutOfRange(at));
    }
    check_page_list(document)?;
    keeping_labels(document, |document| {
        document
            .new_page_at(at as i32, size.width, size.height)
            .map_err(Error::from)
    })
}

/// Runs `add`, which puts pages before page `at`. When it fails, the pages
/// it had put there already go again: the window still counts the old ones,
/// and its next mark would land on another page.
fn adding_pages(
    document: &mut PdfDocument,
    at: usize,
    add: impl FnOnce(&mut PdfDocument) -> Result<()>,
) -> Result<()> {
    let before = page_count(document)?;
    let added = add(document);
    if added.is_err() {
        while page_count(document)? > before {
            document.delete_page(at as i32)?;
        }
    }
    added
}

pub(crate) fn insert_document(
    document: &mut PdfDocument,
    at: usize,
    bytes: &[u8],
) -> Result<usize> {
    if at > page_count(document)? {
        return Err(Error::PageOutOfRange(at));
    }
    check_page_list(document)?;
    let source = PdfDocument::from_bytes(bytes).map_err(|error| Error::Open(error.to_string()))?;
    if source.needs_password().unwrap_or(false) {
        return Err(Error::PasswordProtected);
    }
    let count = page_count(&source)?;
    let pairs: Vec<(usize, usize)> = (0..count).map(|page| (page, at + page)).collect();
    keeping_labels(document, |document| {
        adding_pages(document, at, |document| {
            let mut map = document.new_graft_map()?;
            copy_pages(document, &mut map, &source, &pairs, &PAGE_KEYS, &|_| true)?;
            layers::add_layers(document, &mut map, &source)
        })
    })?;
    Ok(count)
}

#[cfg(test)]
mod tests;
