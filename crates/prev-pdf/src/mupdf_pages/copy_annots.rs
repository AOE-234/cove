use super::*;
use crate::mupdf_annotations::find;

/// Whether a link goes to a place in its own document, which a copy of
/// the page elsewhere cannot keep.
fn is_internal_link(annot: &PdfObject) -> Result<bool> {
    if annot.get_dict("Dest")?.is_some() {
        return Ok(true);
    }
    let action = annot.get_dict("A")?;
    Ok(action
        .and_then(|action| name(&action, "S"))
        .is_none_or(|kind| kind != b"URI"))
}

/// Copies the entries of `source` into a new dictionary, leaving out
/// `skip`.
fn copy_dict(
    document: &PdfDocument,
    map: &mut PdfGraftMap,
    source: &PdfObject,
    skip: &[&[u8]],
) -> Result<PdfObject> {
    let mut dict = document.new_dict()?;
    for (key, value) in dict_entries(source)? {
        // A `null` value is as good as no entry.
        let Some(value) = value else {
            continue;
        };
        if skip.contains(&key.as_slice()) {
            continue;
        }
        let value = map.graft_object(&value)?;
        dict.dict_put(key, value)?;
    }
    Ok(dict)
}

/// Copies a form field and the fields above it, once each, linking the
/// copies as parent and kid. Returns the copy's reference. `depth` is how many
/// fields were followed up to this one.
fn copy_field(
    document: &mut PdfDocument,
    map: &mut PdfGraftMap,
    field: &PdfObject,
    copies: &mut HashMap<i32, PdfObject>,
    roots: &mut Vec<PdfObject>,
    depth: u32,
) -> Result<PdfObject> {
    let number = field.as_indirect()?;
    if let Some(copy) = copies.get(&number) {
        return copy.try_clone().map_err(Error::from);
    }
    let mut dict = copy_dict(document, map, field, &[b"Parent", b"Kids", b"P"])?;
    dict.dict_put("Kids", document.new_array()?)?;
    let reference = document.add_object(&dict)?;
    copies.insert(number, reference.try_clone()?);
    attach_field(document, map, field, &reference, copies, roots, depth)?;
    Ok(reference)
}

/// Makes the copy of `field` a kid of its parent's copy, or a top-level
/// field when it has no parent or that is too far up.
fn attach_field(
    document: &mut PdfDocument,
    map: &mut PdfGraftMap,
    field: &PdfObject,
    copy: &PdfObject,
    copies: &mut HashMap<i32, PdfObject>,
    roots: &mut Vec<PdfObject>,
    depth: u32,
) -> Result<()> {
    let parent = field
        .get_dict("Parent")?
        .filter(|parent| parent.is_indirect().unwrap_or(false));
    let Some(parent) = parent.filter(|_| depth < FIELD_DEPTH) else {
        roots.push(copy.try_clone()?);
        return Ok(());
    };
    let parent_copy = copy_field(document, map, &parent, copies, roots, depth + 1)?;
    let mut copy = copy.try_clone()?;
    copy.dict_put("Parent", parent_copy.try_clone()?)?;
    let mut kids = parent_copy
        .get_dict("Kids")?
        .ok_or_else(|| Error::Engine("a copied field has no kids".into()))?;
    kids.array_push(copy)?;
    Ok(())
}

/// Copies the annotations of source pages onto the copies made of them
/// through `map`, so what both use leads to one copy. Form fields come along
/// with the fields above them; links into the source document and popups are
/// left behind.
pub(super) fn copy_annotations(
    document: &mut PdfDocument,
    map: &mut PdfGraftMap,
    source: &PdfDocument,
    pairs: &[(usize, usize)],
    keep: &dyn Fn(&PdfObject) -> bool,
) -> Result<()> {
    // Top-level fields, and the copies of every field by source number.
    let mut fields = Vec::new();
    let mut fields_copied = HashMap::new();
    for &(from, to) in pairs {
        let source_page = source.find_page(from as i32)?;
        let Some(annots) = source_page.get_dict("Annots")? else {
            continue;
        };
        if !annots.is_array()? {
            continue;
        }
        let mut target_page = document.find_page(to as i32)?;
        let mut copied = document.new_array()?;
        for index in 0..annots.len()? {
            let Some(annot) = annots.get_array(index as i32)? else {
                continue;
            };
            if !annot.is_dict()? {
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
            dict.dict_put("P", target_page.try_clone()?)?;
            let reference = document.add_object(&dict)?;
            if subtype == b"Widget" {
                attach_field(
                    document,
                    map,
                    &annot,
                    &reference,
                    &mut fields_copied,
                    &mut fields,
                    0,
                )?;
            }
            copied.array_push(reference)?;
        }
        if copied.len()? > 0 {
            target_page.dict_put("Annots", copied)?;
        }
    }
    if fields.is_empty() {
        return Ok(());
    }
    let mut catalog = document.catalog()?;
    let source_form = source
        .catalog()
        .and_then(|catalog| catalog.get_dict("AcroForm"))?;
    let mut form = match catalog.get_dict("AcroForm")? {
        Some(mut form) => {
            if let Some(source_form) = source_form {
                join_forms(document, map, &source_form, &mut form, &mut fields)?;
            }
            form
        }
        None => {
            let mut form = document.new_dict()?;
            if let Some(source_form) = source_form {
                for key in ["DA", "DR", "NeedAppearances"] {
                    if let Some(value) = source_form.get_dict(key)? {
                        let value = map.graft_object(&value)?;
                        form.dict_put(key, value)?;
                    }
                }
            }
            let form = document.add_object(&form)?;
            catalog.dict_put("AcroForm", form.try_clone()?)?;
            form
        }
    };
    let mut list = array_in(document, &mut form, "Fields")?;
    let renames = unique_field_names(&list, &fields)?;
    for mut field in fields {
        if let Some(name) = field_name(&field)
            && let Some(new) = renames.get(&name)
        {
            field.dict_put("T", document.new_string(new)?)?;
        }
        list.array_push(field)?;
    }
    Ok(())
}

/// Gives `form` what the copied `fields` relied on in their own form: the
/// fonts their text names, and the style of those that name none.
fn join_forms(
    document: &PdfDocument,
    map: &mut PdfGraftMap,
    source: &PdfObject,
    form: &mut PdfObject,
    fields: &mut [PdfObject],
) -> Result<()> {
    // Values the source had not drawn are blank in other readers until this
    // asks for them.
    if let Some(asks) = source.get_dict("NeedAppearances")?
        && asks.as_bool().unwrap_or(false)
    {
        form.dict_put("NeedAppearances", document.new_bool(true))?;
    }
    if let Some(resources) = source.get_dict("DR")? {
        match form.get_dict("DR")? {
            None => form.dict_put("DR", map.graft_object(&resources)?)?,
            Some(mut own) => add_missing(map, &resources, &mut own, 1)?,
        }
    }
    let Some(style) = source.get_dict("DA")? else {
        return Ok(());
    };
    match form.get_dict("DA")? {
        None => form.dict_put("DA", map.graft_object(&style)?)?,
        Some(own) if own.as_string()? == style.as_string()? => {}
        Some(_) => {
            for field in fields {
                if field.get_dict("DA")?.is_none() {
                    field.dict_put("DA", map.graft_object(&style)?)?;
                }
            }
        }
    }
    Ok(())
}

/// Copies what `source` has and `target` lacks, looking `depth` dictionaries
/// further in.
fn add_missing(
    map: &mut PdfGraftMap,
    source: &PdfObject,
    target: &mut PdfObject,
    depth: usize,
) -> Result<()> {
    for (key, value) in dict_entries(source)? {
        let Some(value) = value else {
            continue;
        };
        match target.get_dict(&*key)? {
            None => target.dict_put(key, map.graft_object(&value)?)?,
            Some(mut own) if depth > 0 && own.is_dict()? && value.is_dict()? => {
                add_missing(map, &value, &mut own, depth - 1)?;
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// A field's own (partial) name, as text.
fn field_name(field: &PdfObject) -> Option<String> {
    field.get_dict("T").ok()??.as_string().ok()
}

/// New names for copied top-level `fields` whose names the document's
/// `existing` fields already have. Fields of the same name are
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
    for index in 0..existing.len()? {
        if let Some(name) = existing
            .get_array(index as i32)?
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

/// A one-page copy of `page` with the annotations `keep` accepts, and
/// with the page's own contents or without them. What is hidden in the
/// document shows in it, unless it is `shown_as_here`.
pub(crate) fn page_copy(
    document: &PdfDocument,
    page: usize,
    keep: &dyn Fn(&PdfObject) -> bool,
    empty: bool,
    shown_as_here: bool,
) -> Result<PdfDocument> {
    let mut copy = PdfDocument::new()?;
    let mut map = copy.new_graft_map()?;
    // An appearance without resources of its own is drawn with the page's.
    let keys = &PAGE_KEYS[usize::from(empty)..];
    copy_pages(&mut copy, &mut map, document, &[(page, 0)], keys, keep)?;
    if shown_as_here {
        layers::add_layers(&mut copy, &mut map, document)?;
    }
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
    let mark = entry_as_written(document, page, id)?;
    let without = page_copy(
        document,
        page,
        &|annot| annot.to_string() != mark,
        false,
        true,
    )?;
    Ok((without, alone(document, page, id)?))
}

/// A copy of `page` with annotation `id` alone on an empty page. The
/// document is not changed.
pub(crate) fn alone(document: &PdfDocument, page: usize, id: &str) -> Result<PdfDocument> {
    let mark = entry_as_written(document, page, id)?;
    page_copy(
        document,
        page,
        &|annot| annot.to_string() == mark,
        true,
        true,
    )
}

fn entry_as_written(document: &PdfDocument, page: usize, id: &str) -> Result<String> {
    let page = document.load_pdf_page(check_page(document, page)?)?;
    Ok(find(&page, id)?.object().to_string())
}

/// A copy of `page` with its annotations and none of its own contents,
/// to draw the markup over something else.
pub(crate) fn annotations_alone(document: &PdfDocument, page: usize) -> Result<PdfDocument> {
    check_page(document, page)?;
    page_copy(document, page, &|_| true, true, false)
}
