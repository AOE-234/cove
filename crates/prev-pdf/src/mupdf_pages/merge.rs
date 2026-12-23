//! Merging equal objects in a copy about to be written.

use std::collections::hash_map::Entry;

use super::*;

/// What an object holds: all but its references, and where those lead, 0 for
/// nowhere, as a `null` does.
type Content = (Vec<u8>, Vec<i32>);

/// In `copy`, a document about to be written whole: points every reference
/// to one of several equal objects at the first of them, so writing leaves
/// the others out. Streams stay apart, and so do pages and the marks on them:
/// were two alike made one, a change to it could show on both pages. MuPDF
/// merges at clean-up level 3, marks too, but by comparing each object with
/// every other: ten seconds for a tagged textbook.
pub(super) fn merge_equal_objects(copy: &PdfDocument) -> Result<()> {
    let mut apart = HashSet::new();
    for index in 0..page_count(copy)? {
        let page = copy.find_page(index as i32)?;
        apart.insert(page.as_indirect().unwrap_or(0));
        if let Some(marks) = page.get_dict("Annots")? {
            keep_apart(&marks, &mut apart, 0)?;
        }
    }
    let mut contents = BTreeMap::new();
    let found = walk_objects(copy, |number, object| {
        if !apart.contains(&number)
            && !is_page_node(object)?
            && !copy.new_indirect(number, 0)?.is_stream()?
        {
            let mut content = Content::default();
            if read(object, &mut content, 0)? {
                contents.insert(number, content);
            }
        }
        Ok(())
    })?;

    let mut merged: HashMap<i32, i32> = HashMap::new();
    let first = |merged: &HashMap<i32, i32>, mut number: i32| {
        while let Some(&earlier) = merged.get(&number) {
            number = earlier;
        }
        number
    };
    for (_, references) in contents.values_mut() {
        for to in references {
            if !found.contains(to) {
                *to = 0;
            }
        }
    }
    // Two objects can turn out equal once those they lead to have merged.
    loop {
        let before = merged.len();
        let mut seen = HashMap::new();
        for (&number, (rest, references)) in &contents {
            if merged.contains_key(&number) {
                continue;
            }
            let references: Vec<i32> = references.iter().map(|&to| first(&merged, to)).collect();
            match seen.entry((rest, references)) {
                Entry::Occupied(earlier) => {
                    merged.insert(number, *earlier.get());
                }
                Entry::Vacant(place) => {
                    place.insert(number);
                }
            }
        }
        if merged.len() == before {
            break;
        }
    }
    if merged.is_empty() {
        return Ok(());
    }
    let to = |number| first(&merged, number);
    for number in found.into_iter().filter(|at| !merged.contains_key(at)) {
        if let Some(holder) = copy.new_indirect(number, 0)?.resolve()? {
            redirect(copy, holder, &to, 0)?;
        }
    }
    redirect(copy, copy.trailer()?, &to, 0)
}

/// Adds `value` to `apart` with all that belongs to it, such as the list of
/// a mark's pictures, but not what a mark only leads to.
fn keep_apart(value: &PdfObject, apart: &mut HashSet<i32>, depth: u32) -> Result<()> {
    const AWAY: [&[u8]; 6] = [b"P", b"Popup", b"IRT", b"Dest", b"A", b"AA"];
    let known = value.is_indirect()? && !apart.insert(value.as_indirect()?);
    if known || depth > FIELD_DEPTH || value.is_stream()? {
        return Ok(());
    }
    if value.is_array()? {
        for index in 0..value.len()? {
            if let Some(item) = value.get_array(index as i32)? {
                keep_apart(&item, apart, depth + 1)?;
            }
        }
    } else if value.is_dict()? {
        for (key, item) in dict_entries(value)? {
            if let Some(item) = item
                && !AWAY.contains(&&key[..])
            {
                keep_apart(&item, apart, depth + 1)?;
            }
        }
    }
    Ok(())
}

fn refer(to: i32, content: &mut Content) {
    content.0.push(b'R');
    content.1.push(to);
}

/// Adds `value` to `content`, so that only equal values give equal content.
/// The entries of a dictionary count in any order. False when it is nested
/// too deep for [`redirect`] to follow.
fn read(value: &PdfObject, content: &mut Content, depth: u32) -> Result<bool> {
    if depth > FIELD_DEPTH {
        return Ok(false);
    }
    let mut leaf = |kind: u8, bytes: &[u8]| {
        content.0.push(kind);
        content.0.extend((bytes.len() as u64).to_le_bytes());
        content.0.extend(bytes);
    };
    if value.is_indirect()? {
        refer(value.as_indirect()?, content);
    } else if value.is_name()? {
        leaf(b'/', &value.as_name()?);
    } else if value.is_string()? {
        leaf(b'(', &value.as_bytes()?);
    } else if value.is_real()? {
        // Adding zero makes one of the two zeros a real number can be.
        leaf(b'.', &(value.as_float()? + 0.).to_le_bytes());
    } else if value.is_array()? {
        content.0.push(b'[');
        for index in 0..value.len()? {
            match value.get_array(index as i32)? {
                Some(item) if !read(&item, content, depth + 1)? => return Ok(false),
                Some(_) => {}
                None => refer(0, content),
            }
        }
        content.0.push(b']');
    } else if value.is_dict()? {
        let mut entries = dict_entries(value)?;
        entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        content.0.push(b'<');
        for (key, item) in entries {
            content.0.extend((key.len() as u64).to_le_bytes());
            content.0.extend(key);
            match item {
                Some(item) if !read(&item, content, depth + 1)? => return Ok(false),
                Some(_) => {}
                None => refer(0, content),
            }
        }
        content.0.push(b'>');
    } else {
        // Whole numbers, and yes and no.
        leaf(b'=', value.to_string().as_bytes());
    }
    Ok(true)
}
