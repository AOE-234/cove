use super::*;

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
            style.font_size = appearance.size;
            style.text_color = rgb(appearance.color).unwrap_or(Rgb::BLACK);
        }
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

fn choice_options(widget_object: &PdfObject) -> Vec<String> {
    let Some(options) = widget_object.get_dict_inheritable("Opt").ok().flatten() else {
        return Vec::new();
    };
    let count = options.len().unwrap_or(0);
    (0..count as i32)
        .filter_map(|index| {
            let option = options.get_array(index).ok()??;
            if option.is_array().ok()? {
                // [export value, shown text]: the export value is what is set.
                option.get_array(0).ok()??.as_string().ok()
            } else {
                option.as_string().ok()
            }
        })
        .collect()
}

fn font_size(widget_object: &PdfObject) -> f32 {
    widget_object
        .get_dict_inheritable("DA")
        .ok()
        .flatten()
        .and_then(|da| da.as_string().ok())
        .and_then(|da| {
            let words: Vec<&str> = da.split_whitespace().collect();
            let position = words.iter().position(|word| *word == "Tf")?;
            words.get(position.checked_sub(1)?)?.parse().ok()
        })
        .unwrap_or(0.0)
}

pub(crate) fn read_fields(page: &PdfPage) -> Result<Vec<Field>> {
    let space = Space::of(page)?;
    let mut fields = Vec::new();
    for widget in page.widgets() {
        let Ok(widget_type) = widget.r#type() else {
            continue;
        };
        let flags = widget
            .field_flags()
            .unwrap_or(mupdf::pdf::FieldFlags::empty());
        let object = widget.annotation().object();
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
            },
            WidgetType::Signature => FieldKind::Signature,
            WidgetType::Button | WidgetType::Unknown => FieldKind::Button,
        };
        let on_value = matches!(kind, FieldKind::Checkbox | FieldKind::Radio)
            .then(|| on_state(&object))
            .flatten();
        fields.push(Field {
            id: widget.xref().map_err(engine_error)?,
            name: widget.name().ok().flatten().unwrap_or_default(),
            kind,
            rect: space.rect(widget.annotation().rect().map_err(engine_error)?),
            value: widget.value().ok().flatten().unwrap_or_default(),
            on_value,
            read_only: flags.contains(mupdf::pdf::FieldFlags::READ_ONLY),
            font_size: font_size(&object),
        });
    }
    Ok(fields)
}
