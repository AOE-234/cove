use super::*;
use crate::annotation::ChoiceOption;

pub(crate) fn read_annotations(page: &PdfPage) -> Result<Vec<Annotation>> {
    let space = Space::of(page)?;
    let mut annotations = Vec::new();
    for annot in page.annotations() {
        let Ok(annotation_type) = annot.r#type() else {
            continue;
        };
        if hidden_type(annotation_type) {
            continue;
        }
        annotations.push(read_annotation(&annot, annotation_type, space)?);
    }
    Ok(annotations)
}

pub(super) fn read_annotation(
    annot: &PdfAnnotation,
    annotation_type: PdfAnnotationType,
    space: Space,
) -> Result<Annotation> {
    let markup = |style| -> Result<Kind> {
        let quads = annot.quad_points().map_err(engine_error)?;
        Ok(Kind::Markup {
            style,
            quads: quads.into_iter().map(|quad| space.quad(quad)).collect(),
        })
    };
    let points = |points: Vec<mupdf::Point>| -> Vec<Point> {
        points.into_iter().map(|point| space.point(point)).collect()
    };
    let kind = match annotation_type {
        PdfAnnotationType::Highlight => markup(TextMarkup::Highlight)?,
        PdfAnnotationType::Underline => markup(TextMarkup::Underline)?,
        PdfAnnotationType::StrikeOut => markup(TextMarkup::StrikeOut)?,
        PdfAnnotationType::Squiggly => markup(TextMarkup::Squiggly)?,
        PdfAnnotationType::Ink => Kind::Ink(
            annot
                .ink_list()
                .map_err(engine_error)?
                .into_iter()
                .map(points)
                .collect(),
        ),
        PdfAnnotationType::Square => Kind::Square,
        PdfAnnotationType::Circle => Kind::Circle,
        PdfAnnotationType::Line => {
            let (start, end) = annot.line().map_err(engine_error)?;
            let (first, last) = annot
                .line_ending_styles()
                .unwrap_or((LineEndingStyle::None, LineEndingStyle::None));
            Kind::Line {
                start: space.point(start),
                end: space.point(end),
                endings: (line_end(first), line_end(last)),
            }
        }
        PdfAnnotationType::Polygon => {
            Kind::Polygon(points(annot.vertices().map_err(engine_error)?))
        }
        PdfAnnotationType::PolyLine => {
            Kind::PolyLine(points(annot.vertices().map_err(engine_error)?))
        }
        PdfAnnotationType::FreeText => Kind::FreeText,
        PdfAnnotationType::Text => Kind::Note,
        PdfAnnotationType::Stamp => Kind::Stamp,
        PdfAnnotationType::Redact => Kind::Redact,
        other => Kind::Other(format!("{other:?}")),
    };
    let rect = space.rect(annot.rect().map_err(engine_error)?);
    let mut style = Style {
        color: rgb(annot.color().ok().flatten()),
        fill: (kind != Kind::Redact)
            .then(|| rgb(annot.interior_color().ok().flatten()))
            .flatten(),
        line_width: annot.border_width().unwrap_or(1.0),
        dashed: annot.border_style().ok() == Some(AnnotationBorderStyle::Dashed),
        opacity: annot.opacity().unwrap_or(1.0),
        ..Style::default()
    };
    if kind == Kind::FreeText {
        if let Ok(Some(appearance)) = annot.default_appearance() {
            style.font = Font::from_resource_name(&appearance.font_name);
            // Size 0 asks the reader to choose, and MuPDF draws 12.
            style.font_size = if appearance.size > 0. {
                appearance.size
            } else {
                12.
            };
            style.text_color = rgb(appearance.color).unwrap_or(Rgb::BLACK);
        }
        style.wrap_width = annot
            .object()
            .get_dict("CoveWrapWidth")
            .ok()
            .flatten()
            .and_then(|n| n.as_float().ok())
            .filter(|width| width.is_finite() && *width > 0.);
        style.align = match annot.quadding() {
            Ok(AnnotationTextAlign::Center) => Align::Center,
            Ok(AnnotationTextAlign::Right) => Align::Right,
            _ => Align::Left,
        };
    }
    let object = annot.object();
    if kind == Kind::Redact
        && object
            .get_dict("RO")
            .ok()
            .flatten()
            .and_then(|form| form.get_dict("CoveFill").ok().flatten())
            .is_some()
    {
        style.fill = object.get_dict("IC").ok().flatten().and_then(|array| {
            let rgb = [0, 1, 2].map(|index| array.get_array(index).ok().flatten()?.as_float().ok());
            Some(Rgb::new(rgb[0]?, rgb[1]?, rgb[2]?))
        });
    }
    let contents = annot
        .contents()
        .ok()
        .flatten()
        .unwrap_or_default()
        .to_owned();
    // Rich text only counts when it styles some of the text; its text
    // then stands, as the one Acrobat shows.
    let runs = if kind == Kind::FreeText {
        object
            .get_dict("RC")
            .ok()
            .flatten()
            .and_then(|value| value.as_bytes().ok())
            .and_then(|bytes| rich::from_xhtml(&rich::decode_text_string(&bytes)))
            .filter(|runs| rich::is_styled(runs))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let contents = if runs.is_empty() {
        contents
    } else {
        rich::plain(&runs)
    };
    Ok(Annotation {
        id: annotation_id(annot),
        named: string_entry(&object, "NM").is_some(),
        kind,
        rect,
        style,
        contents,
        runs,
        subject: string_entry(&object, "Subj"),
        author: annot
            .author()
            .ok()
            .flatten()
            .filter(|author| !author.trim().is_empty())
            .map(str::to_owned),
    })
}

pub(super) fn on_state(widget_object: &PdfObject) -> Option<String> {
    let normal = widget_object.get_dict("AP").ok()??.get_dict("N").ok()??;
    let count = normal.dict_len().ok()?;
    (0..count as i32).find_map(|index| {
        let key = normal.get_dict_key(index).ok()??;
        let name = String::from_utf8(key.as_name().ok()?).ok()?;
        (name != "Off").then_some(name)
    })
}

fn choice_options(widget_object: &PdfObject) -> Vec<ChoiceOption> {
    let Some(options) = widget_object.get_dict_inheritable("Opt").ok().flatten() else {
        return Vec::new();
    };
    let count = options.len().unwrap_or(0);
    (0..count as i32)
        .filter_map(|index| {
            let option = options.get_array(index).ok()??;
            let (value, label) = if option.is_array().ok()? {
                let value = option.get_array(0).ok()??.as_string().ok()?;
                let label = option
                    .get_array(1)
                    .ok()
                    .flatten()
                    .and_then(|s| s.as_string().ok())
                    .unwrap_or_else(|| value.clone());
                (value, label)
            } else {
                let value = option.as_string().ok()?;
                (value.clone(), value)
            };
            Some(ChoiceOption { value, label })
        })
        .collect()
}

pub(crate) fn read_fields(document: &PdfDocument, page: &PdfPage) -> Result<Vec<Field>> {
    let space = Space::of(page)?;
    let mut fields = Vec::new();
    for widget in page.widgets() {
        let Ok(widget_type) = widget.r#type() else {
            continue;
        };
        fields.push(read_field(&widget, widget_type, space)?);
    }
    if fields.len() < 2 {
        return Ok(fields);
    }
    let tabs = page
        .object()
        .get_dict("Tabs")
        .ok()
        .flatten()
        .and_then(|t| t.as_name().ok());
    match tabs.as_deref() {
        Some(b"A" | b"W") => {}
        Some(b"S") => {
            let order = structure_order(document);
            fields.sort_by_key(|f| order.get(&f.id).copied().unwrap_or(usize::MAX));
        }
        Some(b"C") => fields.sort_by(|a, b| {
            a.rect
                .x0
                .total_cmp(&b.rect.x0)
                .then(a.rect.y0.total_cmp(&b.rect.y0))
        }),
        _ => {
            fields.sort_by(|a, b| a.rect.y0.total_cmp(&b.rect.y0));
            // Boxes on one line are rarely at exactly the same height.
            for row in fields.chunk_by_mut(|a, b| b.rect.y0 < a.rect.center().y) {
                row.sort_by(|a, b| a.rect.x0.total_cmp(&b.rect.x0));
            }
        }
    }
    Ok(fields)
}

/// The dictionary holding a widget's value. A named widget owns its value.
/// Unnamed widgets share their parent's.
pub(super) fn value_owner(widget: &PdfObject) -> Result<PdfObject> {
    match widget.get_dict("Parent").map_err(engine_error)? {
        Some(parent) if widget.get_dict("T").map_err(engine_error)?.is_none() => Ok(parent),
        _ => widget.try_clone().map_err(engine_error),
    }
}

pub(super) fn read_field(
    widget: &mupdf::pdf::PdfWidget,
    widget_type: WidgetType,
    space: Space,
) -> Result<Field> {
    let flags = widget
        .field_flags()
        .unwrap_or(mupdf::pdf::FieldFlags::empty());
    let object = widget.annotation().object();
    let appearance = widget.annotation().default_appearance().ok().flatten();
    let kind = match widget_type {
        WidgetType::Text => FieldKind::Text {
            multiline: flags.contains(mupdf::pdf::FieldFlags::MULTILINE),
            password: flags.contains(mupdf::pdf::FieldFlags::PASSWORD),
        },
        WidgetType::Checkbox => FieldKind::Checkbox,
        WidgetType::RadioButton => FieldKind::Radio,
        WidgetType::Combobox | WidgetType::Listbox => FieldKind::Choice {
            options: choice_options(&object),
            combo: widget_type == WidgetType::Combobox,
            editable: widget_type == WidgetType::Combobox
                && flags.contains(mupdf::pdf::FieldFlags::EDIT),
        },
        WidgetType::Signature => FieldKind::Signature,
        WidgetType::Button | WidgetType::Unknown => FieldKind::Button,
    };
    let on_value = matches!(kind, FieldKind::Checkbox | FieldKind::Radio)
        .then(|| on_state(&object))
        .flatten();
    let id = widget.xref().map_err(engine_error)?;
    Ok(Field {
        id,
        owner: value_owner(&object)?.as_indirect().unwrap_or(id),
        name: widget.name().ok().flatten().unwrap_or_default(),
        kind,
        rect: space.rect(widget.annotation().rect().map_err(engine_error)?),
        value: widget.value().ok().flatten().unwrap_or_default(),
        on_value,
        read_only: flags.contains(mupdf::pdf::FieldFlags::READ_ONLY)
            || widget.annotation().flags().is_ok_and(|f| {
                f.intersects(
                    AnnotationFlags::IS_HIDDEN
                        | AnnotationFlags::NO_VIEW
                        | AnnotationFlags::IS_INVISIBLE,
                )
            }),
        font_size: appearance.as_ref().map_or(0., |a| a.size),
        font: appearance.map_or(Font::Helvetica, |a| Font::from_resource_name(&a.font_name)),
        padding: 2. * widget.annotation().border_width().unwrap_or(1.),
        max_len: object
            .get_dict_inheritable("MaxLen")
            .ok()
            .flatten()
            .and_then(|n| n.as_int().ok())
            .filter(|n| *n > 0)
            .map(|n| n as usize),
    })
}

// Tagged forms can specify a reading order independent of /Annots.
fn structure_order(document: &PdfDocument) -> std::collections::HashMap<i32, usize> {
    use std::collections::{HashMap, HashSet};
    let mut order = HashMap::new();
    let mut visited = HashSet::new();
    let root = document
        .catalog()
        .and_then(|c| c.get_dict("StructTreeRoot"))
        .ok()
        .flatten();
    let mut stack: Vec<_> = root.into_iter().collect();
    while let Some(node) = stack.pop() {
        if let Ok(id) = node.as_indirect()
            && id > 0
            && !visited.insert(id)
        {
            continue;
        }
        if node.is_array().unwrap_or(false) {
            for i in (0..node.len().unwrap_or(0) as i32).rev() {
                if let Ok(Some(child)) = node.get_array(i) {
                    stack.push(child);
                }
            }
        } else if node.is_dict().unwrap_or(false) {
            if let Ok(Some(obj)) = node.get_dict("Obj")
                && let Ok(id) = obj.as_indirect()
            {
                order.insert(id, order.len());
            } else if let Ok(Some(kids)) = node.get_dict("K") {
                stack.push(kids);
            }
        }
    }
    order
}
