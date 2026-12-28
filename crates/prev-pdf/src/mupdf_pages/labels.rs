//! Page labels across page changes. They are kept as one flat, sorted list
//! with every value written out: MuPDF shifts the ranges of a list in place,
//! and of a list spread over branches or shared objects it lost some. Where a
//! removed page had a range to itself, two then start at one page; the last
//! one counts.
//! In a document without labels it makes some up, numbering pages from 1
//! again where one was inserted at the start; those go.

use super::*;

pub(super) fn page_labels(document: &PdfDocument) -> Result<Option<String>> {
    let Some(labels) = document.catalog()?.get_dict("PageLabels")? else {
        return Ok(None);
    };
    let mut ranges = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut branches = vec![labels];
    while let Some(branch) = branches.pop() {
        if branch.is_indirect()? && !seen.insert(branch.as_indirect()?) {
            continue;
        }
        if let Some(nums) = branch.get_dict("Nums")? {
            for at in (1..nums.len()? as i32).step_by(2) {
                if let Some(first) = nums.get_array(at - 1)?.filter(is_number)
                    && let Some(range) = nums.get_array(at)?
                {
                    ranges.insert(first.as_int()?, written(&range)?);
                }
            }
        }
        if let Some(kids) = branch.get_dict("Kids")? {
            for at in 0..kids.len()? as i32 {
                branches.extend(kids.get_array(at)?);
            }
        }
    }
    let ranges: Vec<String> = ranges
        .into_iter()
        .map(|(first, range)| format!("{first} {range}"))
        .collect();
    Ok(Some(format!("<</Nums[{}]>>", ranges.join(" "))))
}

fn is_number(value: &PdfObject) -> bool {
    value.is_int().unwrap_or(false)
}

fn written(range: &PdfObject) -> Result<String> {
    let mut out = String::from("<<");
    for key in ["S", "P", "St"] {
        if let Some(value) = range.get_dict(key)?
            && let Some(value) = value.resolve()?
        {
            out.push_str(&format!("/{key} "));
            write_pdf_text(&value, &mut out, &mut Vec::new(), false)?;
            out.push(' ');
        }
    }
    out.push_str(">>");
    Ok(out)
}

pub(super) fn set_page_labels(document: &PdfDocument, labels: Option<&str>) -> Result<()> {
    let mut catalog = document.catalog()?;
    match labels {
        Some(labels) => catalog
            .dict_put("PageLabels", document.new_object_from_str(labels)?)
            .map_err(Error::from),
        None => catalog.dict_delete("PageLabels").map_err(Error::from),
    }
}

pub(super) fn keeping_labels<T>(
    document: &mut PdfDocument,
    change: impl FnOnce(&mut PdfDocument) -> Result<T>,
) -> Result<T> {
    let before = page_labels(document)?;
    set_page_labels(document, before.as_deref())?;
    let result = change(document)?;
    let after = before.and(page_labels(document)?);
    set_page_labels(document, after.as_deref())?;
    Ok(result)
}
