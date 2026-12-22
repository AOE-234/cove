//! A fillable field's light blue tint. The one in use has a border, which the
//! others' editors draw for themselves.
use super::*;
use iced::advanced::Renderer as _;

/// Preview's light blue over a form field that can be filled in.
pub(super) const TINT: Color = Color::from_rgba8(80, 140, 255, 0.12);

pub(super) fn tint(
    renderer: &mut iced::Renderer,
    theme: &Theme,
    viewer: &PdfViewer,
    field: &prev_pdf::annotation::Field,
    bounds: Rectangle,
) {
    let round = field.kind == FieldKind::Radio;
    let editing = viewer.edit.field.as_ref();
    let bordered = (round || field.kind == FieldKind::Checkbox)
        && editing.is_some_and(|edit| edit.field.id == field.id);
    renderer.fill_quad(
        Quad {
            bounds,
            border: Border {
                radius: if round {
                    (bounds.width.min(bounds.height) / 2.).into()
                } else {
                    0.0.into()
                },
                color: theme.palette().primary,
                width: if bordered { 2. } else { 0. },
            },
            ..Quad::default()
        },
        Background::Color(TINT),
    );
}
