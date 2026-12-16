use super::*;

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
