/// The method used to set colors for [`PdfAnnotation::set_color`] - each float inside should
/// contain a value between [0, 1.0], with 1.0 being the most intense. A 1.0 for Self::Gray
/// indicates white.
///
/// [`PdfAnnotation::set_color`]: crate::pdf::PdfAnnotation::set_color
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnnotationColor {
    Gray(f32),
    Rgb {
        red: f32,
        green: f32,
        blue: f32,
    },
    Cmyk {
        cyan: f32,
        magenta: f32,
        yellow: f32,
        key: f32,
    },
}
