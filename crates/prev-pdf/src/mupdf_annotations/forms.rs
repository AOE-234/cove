use super::*;
use mupdf::pdf::PdfWidget;

impl Field {
    /// Match MuPDF's widget line advance and space-based wrapping. Reserve
    /// room for descenders below the last baseline.
    pub fn text_size(&self, value: &str) -> f32 {
        if self.font_size > 0. {
            return self.font_size;
        }
        let multiline = matches!(
            self.kind,
            FieldKind::Text {
                multiline: true,
                ..
            }
        );
        let width = (self.rect.width() - 2. * self.padding).max(1.);
        let height = (self.rect.height() - 2. * self.padding).max(1.);
        let mut advances = crate::text_box::Advances::new(self.font, false, false);
        let widths: Vec<_> = value
            .replace("\r\n", "\n")
            .chars()
            .map(|c| (c, advances.em(c)))
            .collect();
        if !multiline {
            return height.min(width / widths.iter().map(|(_, w)| w).sum::<f32>());
        }
        let fits = |size: f32| {
            let mut lines = 1;
            let (mut x, mut word) = (0., 0.);
            for &(c, advance) in &widths {
                if matches!(c, '\n' | '\r') {
                    lines += 1;
                    x = 0.;
                    word = 0.;
                    continue;
                }
                x += advance * size;
                word = if c == ' ' { 0. } else { word + advance * size };
                if word > width {
                    return false;
                }
                if x > width {
                    lines += 1;
                    x = word;
                }
            }
            (1.116 * lines as f32 + 0.25) * size <= height
        };
        let (mut low, mut high) = (0., 12.);
        if fits(high) {
            return high;
        }
        for _ in 0..12 {
            let mid = (low + high) / 2.;
            if fits(mid) {
                low = mid;
            } else {
                high = mid;
            }
        }
        low.max(0.01)
    }
}

// Generate a permanent appearance with the displayed label or fitted size.
// Restore the exact original value and automatic-size directive afterwards.
fn draw_field(widget: &mut PdfWidget, field: &Field, form: Option<&PdfObject>) -> Result<()> {
    let mut object = widget.annotation().object();
    let replacement = match field.kind {
        FieldKind::Choice { combo: true, .. } => Some(("V", field.label(&field.value).to_owned())),
        FieldKind::Text { password: true, .. } => {
            Some(("V", "*".repeat(field.value.chars().count())))
        }
        FieldKind::Text {
            multiline: true, ..
        } if field.font_size == 0. => {
            let size = field.text_size(&field.value);
            let da = object
                .get_dict_inheritable("DA")
                .map_err(engine_error)?
                .or_else(|| form?.get_dict("DA").ok().flatten())
                .and_then(|s| s.as_string().ok())
                .unwrap_or_default();
            Some((
                "DA",
                format!("{da} /{} {size} Tf", field.font.resource_name()),
            ))
        }
        _ => None,
    };
    let old = if let Some((key, value)) = replacement {
        let original = object.get_dict(key).map_err(engine_error)?;
        object
            .dict_put(key, PdfObject::new_string(&value).map_err(engine_error)?)
            .map_err(engine_error)?;
        Some((key, original))
    } else {
        None
    };
    let result = widget.request_appearance().and_then(|()| widget.update());
    if let Some((key, original)) = old {
        match original {
            Some(value) => object.dict_put(key, value),
            None => object.dict_delete(key),
        }
        .map_err(engine_error)?;
    }
    result.map_err(engine_error)?;
    Ok(())
}

pub(super) fn refresh_fields(
    document: &PdfDocument,
    page: &PdfPage,
    widgets: &[PdfObject],
    pages: &[usize],
) -> Result<()> {
    let form = document
        .catalog()
        .and_then(|c| c.get_dict("AcroForm"))
        .map_err(engine_error)?;
    let all = form
        .as_ref()
        .and_then(|f| f.get_dict("NeedAppearances").ok().flatten())
        .is_some_and(|v| v.as_bool().unwrap_or(false));
    let mut undrawn = false;
    let mut refresh = |p: &PdfPage| -> Result<()> {
        let space = Space::of(p)?;
        for mut widget in p.widgets() {
            let id = widget.xref().map_err(engine_error)?;
            let changed = widgets.iter().any(|w| w.as_indirect().ok() == Some(id));
            if !changed && !all {
                continue;
            }
            let kind = widget.r#type().map_err(engine_error)?;
            if !matches!(kind, WidgetType::Text | WidgetType::Combobox) {
                undrawn |= kind != WidgetType::Signature
                    && widget
                        .annotation()
                        .object()
                        .get_dict("AP")
                        .map_err(engine_error)?
                        .is_none();
                continue;
            }
            let field = read_field(&widget, kind, space)?;
            if changed || !field.value.is_empty() {
                draw_field(&mut widget, &field, form.as_ref())?;
            }
        }
        Ok(())
    };
    if all {
        for index in 0..document.page_count().map_err(engine_error)? {
            refresh(&document.load_pdf_page(index).map_err(engine_error)?)?;
        }
        // Cove draws text and drop-downs. Other readers still have to draw
        // a tick box or list that came without a picture of its own.
        if !undrawn && let Some(mut form) = form {
            form.dict_delete("NeedAppearances").map_err(engine_error)?;
        }
    } else if pages.is_empty() {
        refresh(page)?;
    } else {
        for &index in pages {
            refresh(&document.load_pdf_page(index as i32).map_err(engine_error)?)?;
        }
    }
    Ok(())
}
