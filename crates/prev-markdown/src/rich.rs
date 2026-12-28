//! Pure-Rust offline rendering for Mermaid diagrams and LaTeX display math
//! inside the Markdown reader, routed through `prev_image::svg::Svg::parse_generated`.

use std::sync::OnceLock;

use latex_rust::{Color as MathColor, Dim, MathFont, SvgOptions, latex_to_svg};
use mermaid_rs_renderer::{LayoutConfig, RenderOptions, Theme as MermaidTheme, render_strict};

use super::Picture;

mod faithful;
pub(super) use faithful::title;

/// Guardrails against runaway inputs locking up rendering or memory.
const MAX_MERMAID_BYTES: usize = 20_000;
const MAX_MATH_BYTES: usize = 8_000;
const MAX_RENDER_SIDE: f32 = 4096.0;
const MAX_RENDER_PIXELS: f64 = 12_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RichKind {
    Mermaid,
    Math,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RichKey {
    pub kind: RichKind,
    pub source: String,
    pub dark: bool,
    /// Document body font size in px for math; `0` for Mermaid diagrams so
    /// text-size stepping reuses the cached high-DPI diagram cleanly.
    pub font_size: u8,
}

impl RichKey {
    pub fn mermaid(source: &str, dark: bool) -> Self {
        Self {
            kind: RichKind::Mermaid,
            source: source.to_owned(),
            dark,
            font_size: 0,
        }
    }

    pub fn math(source: &str, dark: bool, font_size: u8) -> Self {
        Self {
            kind: RichKind::Math,
            source: source.to_owned(),
            dark,
            font_size,
        }
    }
}

#[derive(Debug, Clone)]
pub enum RichOutput {
    Ready {
        picture: Picture,
        height: f32,
        labels: Option<std::sync::Arc<prev_image::svg::DiagramText>>,
    },
    Failed(String),
}

/// True when a fenced code block requests Mermaid rendering.
pub fn is_mermaid_lang(language: Option<&str>) -> bool {
    language.is_some_and(|lang| lang.trim().eq_ignore_ascii_case("mermaid"))
}

/// True when a fenced code block should render as display LaTeX math.
///
/// `math` and `katex` fences always render as math. `latex` and `tex` fences
/// render as math unless they look like a full LaTeX document (preamble macros),
/// in which case they stay syntax-highlighted code.
pub fn is_math_fence(language: Option<&str>, code: &str) -> bool {
    let Some(lang) = language.map(str::trim) else {
        return false;
    };
    if lang.eq_ignore_ascii_case("math") || lang.eq_ignore_ascii_case("katex") {
        return true;
    }
    if lang.eq_ignore_ascii_case("latex") || lang.eq_ignore_ascii_case("tex") {
        return !has_document_preamble(code);
    }
    false
}

fn has_document_preamble(code: &str) -> bool {
    code.contains(r"\documentclass")
        || code.contains(r"\begin{document}")
        || code.contains(r"\usepackage")
}

/// Collects all unique `RichKey` entries present in a parsed Markdown document.
pub fn collect_keys(
    items: &[iced::widget::markdown::Item],
    dark: bool,
    font_size: u8,
    out: &mut Vec<RichKey>,
) {
    use iced::widget::markdown::{Bullet, Item};
    for item in items {
        match item {
            Item::CodeBlock { language, code, .. } => {
                if is_mermaid_lang(language.as_deref()) {
                    out.push(RichKey::mermaid(code, dark));
                } else if is_math_fence(language.as_deref(), code) {
                    out.push(RichKey::math(code, dark, font_size));
                }
            }
            Item::DisplayMath(source) => {
                out.push(RichKey::math(source, dark, font_size));
            }
            Item::Quote(children) => collect_keys(children, dark, font_size, out),
            Item::List { bullets, .. } => {
                for bullet in bullets {
                    let (Bullet::Point { items } | Bullet::Task { items, .. }) = bullet;
                    collect_keys(items, dark, font_size, out);
                }
            }
            Item::Table { columns, rows } => {
                for column in columns {
                    collect_keys(&column.header, dark, font_size, out);
                }
                for cell in rows.iter().flat_map(|row| row.cells()) {
                    collect_keys(cell, dark, font_size, out);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn render_all(
    keys: std::collections::HashSet<RichKey>,
) -> std::collections::HashMap<RichKey, RichOutput> {
    keys.into_iter()
        .map(|key| {
            let image = render_rich(&key);
            (key, image)
        })
        .collect()
}

/// Renders one Mermaid diagram or display LaTeX equation into a Retina `Picture`.
pub fn render_rich(key: &RichKey) -> RichOutput {
    // A source one of the packages cannot take is one picture less, not all
    // that wait behind it.
    std::panic::catch_unwind(|| match key.kind {
        RichKind::Mermaid => render_mermaid(&key.source, key.dark),
        RichKind::Math => render_math(&key.source, key.dark, key.font_size),
    })
    .unwrap_or_else(|_| RichOutput::Failed(NOT_DRAWN.to_owned()))
}

pub(super) const NOT_DRAWN: &str = "stopped before it could finish";

fn render_mermaid(source: &str, dark: bool) -> RichOutput {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return RichOutput::Failed("Empty Mermaid diagram".to_owned());
    }
    if trimmed.len() > MAX_MERMAID_BYTES {
        return RichOutput::Failed("Diagram is too large to render automatically".to_owned());
    }
    let source = match faithful::diagram(trimmed) {
        Ok(source) => source,
        Err(why) => return RichOutput::Failed(why.to_owned()),
    };
    let options = RenderOptions {
        theme: cove_mermaid_theme(dark),
        layout: LayoutConfig::default(),
    };
    let svg_text = match render_strict(&source, options) {
        Ok(svg) => svg,
        Err(err) => return RichOutput::Failed(friendly_mermaid_error(&err.to_string())),
    };
    rasterize_generated_svg(&svg_text, RichKind::Mermaid)
}

fn render_math(source: &str, dark: bool, font_size: u8) -> RichOutput {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return RichOutput::Failed("Empty math expression".to_owned());
    }
    if trimmed.len() > MAX_MATH_BYTES {
        return RichOutput::Failed("Equation is too large to render".to_owned());
    }
    let source = match faithful::formula(trimmed) {
        Ok(source) => source,
        Err(why) => return RichOutput::Failed(why.to_owned()),
    };
    let font = match stix_math_font() {
        Ok(font) => font,
        Err(err) => return RichOutput::Failed(err.clone()),
    };
    // Display equations sit at 1.15× the reading body size. SVG `pt` units are
    // 4/3 CSS pixels at 96 DPI, so `px * 0.75` yields exact matching logical pixels.
    let target_px = f32::from(font_size.clamp(10, 40)) * 1.15;
    let pt_hundredths = (target_px * 75.0).round().max(600.0) as i64;
    let options = SvgOptions {
        font_size_pt: Dim::ratio(pt_hundredths, 100),
        color: if dark {
            MathColor::rgb(0xE1, 0xE3, 0xE8)
        } else {
            MathColor::rgb(0x2E, 0x32, 0x38)
        },
        display: true,
    };
    let svg_text = match latex_to_svg(&source, font, &options) {
        Ok(svg) => svg,
        Err(err) => return RichOutput::Failed(concise_error(&err.to_string())),
    };
    rasterize_generated_svg(&svg_text, RichKind::Math)
}

fn stix_math_font() -> Result<&'static MathFont, &'static String> {
    static FONT: OnceLock<Result<MathFont, String>> = OnceLock::new();
    FONT.get_or_init(|| MathFont::stix_two_math().map_err(|e| e.to_string()))
        .as_ref()
}

fn rasterize_generated_svg(svg_text: &str, kind: RichKind) -> RichOutput {
    let svg = match prev_image::svg::Svg::parse_generated(svg_text.as_bytes()) {
        Ok(svg) => svg,
        Err(err) => return RichOutput::Failed(concise_error(&err.to_string())),
    };
    let (w, h) = svg.size();
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return RichOutput::Failed("Rendered image has zero size".to_owned());
    }
    let mut scale = match kind {
        RichKind::Mermaid => 2.5,
        RichKind::Math => 2.0,
    };
    let max_dim = w.max(h);
    if max_dim * scale > MAX_RENDER_SIDE {
        scale = (MAX_RENDER_SIDE / max_dim).min(scale);
    }
    let area = f64::from(w) * f64::from(h);
    if area * f64::from(scale) * f64::from(scale) > MAX_RENDER_PIXELS {
        scale = ((MAX_RENDER_PIXELS / area).sqrt() as f32).min(scale);
    }
    // Round up as the rasterizer does. Leave room for a fractional last pixel.
    let pixels = |scale: f32| f64::from((w * scale).ceil()) * f64::from((h * scale).ceil());
    if pixels(scale) > MAX_RENDER_PIXELS || (max_dim * scale).ceil() > MAX_RENDER_SIDE {
        scale *= (MAX_RENDER_SIDE - 2.) / MAX_RENDER_SIDE;
    }
    if pixels(scale) > MAX_RENDER_PIXELS || (max_dim * scale).ceil() > MAX_RENDER_SIDE {
        return RichOutput::Failed("This drawing is too large.".into());
    }
    let frame = match svg.render(scale) {
        Ok(frame) => frame,
        Err(err) => return RichOutput::Failed(concise_error(&err.to_string())),
    };
    RichOutput::Ready {
        picture: Picture::new(
            super::pictures::Source::Vector(svg.clone(), scale),
            frame,
            w,
        ),
        height: h,
        labels: (kind == RichKind::Mermaid)
            .then(|| svg.diagram_text())
            .filter(|text| !text.lines.is_empty())
            .map(std::sync::Arc::new),
    }
}

fn friendly_mermaid_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("missing mermaid diagram header")
        || lower.contains("unknown or missing mermaid")
    {
        return "the first line must name a diagram type, such as flowchart".to_owned();
    }
    concise_error(raw)
}

fn concise_error(raw: &str) -> String {
    let line = raw
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("Syntax error")
        .trim();
    let mut out: String = line.chars().take(120).collect();
    if line.chars().count() > 120 {
        out.push('…');
    }
    out
}

/// Cove-matched Light and Dark Mermaid palettes using a single installed sans
/// font so `usvg` resolves every label reliably without CSS fallback loss.
fn cove_mermaid_theme(dark: bool) -> MermaidTheme {
    let mut theme = MermaidTheme::modern();
    theme.font_family = "Helvetica Neue".to_owned();
    theme.font_size = 13.5;

    if dark {
        theme.background = "#222326".to_owned();
        theme.primary_color = "#2B2D31".to_owned();
        theme.primary_border_color = "#636875".to_owned();
        theme.primary_text_color = "#E1E3E8".to_owned();
        theme.text_color = "#E1E3E8".to_owned();
        theme.line_color = "#9EA4B0".to_owned();
        theme.secondary_color = "#2F3238".to_owned();
        theme.tertiary_color = "#26282C".to_owned();
        theme.edge_label_background = "#222326".to_owned();
        theme.cluster_background = "#26282C".to_owned();
        theme.cluster_border = "#3C3F46".to_owned();
        theme.sequence_actor_fill = "#2B2D31".to_owned();
        theme.sequence_actor_border = "#4A4D55".to_owned();
        theme.sequence_actor_line = "#8A8F99".to_owned();
        theme.sequence_note_fill = "#352623".to_owned();
        theme.sequence_note_border = "#E0684D".to_owned();
        theme.sequence_activation_fill = "#34373E".to_owned();
        theme.sequence_activation_border = "#4A4D55".to_owned();
        theme.pie_title_text_color = "#E1E3E8".to_owned();
        theme.pie_section_text_color = "#E1E3E8".to_owned();
        theme.pie_legend_text_color = "#E1E3E8".to_owned();
        theme.pie_stroke_color = "#222326".to_owned();
        theme.pie_outer_stroke_color = "#4A4D55".to_owned();
        theme.pie_colors = [
            "#E0684D", "#5E92BD", "#5CA382", "#D99B4E", "#9A77AD", "#4FA1A3", "#C97B84", "#7D9E5B",
            "#8D84C7", "#C48A5A", "#5F8FA8", "#A38B6D",
        ]
        .map(str::to_owned);
    } else {
        theme.background = "#F7F8F9".to_owned();
        theme.primary_color = "#FFFFFF".to_owned();
        theme.primary_border_color = "#BFC3CA".to_owned();
        theme.primary_text_color = "#2E3238".to_owned();
        theme.text_color = "#2E3238".to_owned();
        theme.line_color = "#7A7F88".to_owned();
        theme.secondary_color = "#F0F1F4".to_owned();
        theme.tertiary_color = "#FFFFFF".to_owned();
        theme.edge_label_background = "#F7F8F9".to_owned();
        theme.cluster_background = "#EFEFF2".to_owned();
        theme.cluster_border = "#D4D7DD".to_owned();
        theme.sequence_actor_fill = "#FFFFFF".to_owned();
        theme.sequence_actor_border = "#BFC3CA".to_owned();
        theme.sequence_actor_line = "#7A7F88".to_owned();
        theme.sequence_note_fill = "#FDF1ED".to_owned();
        theme.sequence_note_border = "#C94D33".to_owned();
        theme.sequence_activation_fill = "#EFEFF2".to_owned();
        theme.sequence_activation_border = "#BFC3CA".to_owned();
        theme.pie_title_text_color = "#2E3238".to_owned();
        theme.pie_section_text_color = "#2E3238".to_owned();
        theme.pie_legend_text_color = "#2E3238".to_owned();
        theme.pie_stroke_color = "#F7F8F9".to_owned();
        theme.pie_outer_stroke_color = "#BFC3CA".to_owned();
        theme.pie_colors = [
            "#C94D33", "#4A789C", "#4E8A6E", "#C88A3B", "#7C5D8A", "#3E8A8C", "#B8636D", "#688749",
            "#6F68AD", "#B37746", "#4B7994", "#8C7458",
        ]
        .map(str::to_owned);
    }
    theme
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_mermaid_returns_clean_error_instead_of_panicking() {
        let out = render_rich(&RichKey::mermaid("not_a_diagram ??? !!! {{{", false));
        assert!(matches!(out, RichOutput::Failed(_)), "{out:?}");
    }

    #[test]
    fn mermaid_carets_follow_the_rendered_glyphs_in_both_themes() {
        for dark in [false, true] {
            for (source, expected) in [
                (
                    "flowchart LR\n A[Café intake] --> B{Mermaid?}\n B -->|Yes| C[Filtered office]\n B -->|No| D[Plain Code]",
                    "Café intake",
                ),
                (
                    "sequenceDiagram\n Gauge->>River: Send measurement",
                    "measurement",
                ),
            ] {
                let RichOutput::Ready {
                    labels: Some(labels),
                    picture,
                    height,
                    ..
                } = render_rich(&RichKey::mermaid(source, dark))
                else {
                    panic!("missing selectable diagram text for {source}");
                };
                assert!(picture.width > 50. && height > 20.);
                assert!(labels.text.contains(expected), "{labels:?}");
                for line in &labels.lines {
                    assert!(line.top >= 0. && line.bottom <= 1. && line.top < line.bottom);
                    for pair in line.stops.windows(2) {
                        let [(x, a), (next_x, b)] = [pair[0], pair[1]];
                        assert!((0.0..=1.0).contains(&x) && x < next_x && next_x <= 1.);
                        assert!(!labels.text[a..b].is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn ordinary_messages_between_named_participants_are_drawn() {
        let drawn = |lines: &str| {
            let source = format!("sequenceDiagram\nparticipant A\nparticipant B\n{lines}");
            match render_rich(&RichKey::mermaid(&source, false)) {
                RichOutput::Ready { labels, .. } => Ok(labels.unwrap().text.clone()),
                RichOutput::Failed(why) => Err(why),
            }
        };
        let words =
            drawn("A->>+B: ask\nalt pH -> low\nB-->>-A: acid\nelse pre-xylem\nB->>A: base\nend")
                .unwrap();
        for word in ["ask", "pH -> low", "acid", "pre-xylem", "base"] {
            assert!(words.contains(word), "{word} is not in {words:?}");
        }
        for wrong in [
            "A->>+C: ask",
            "alt pH -> low\nA->>C: ask\nend",
            "alt pH -> low\nA->>B: ask",
        ] {
            assert!(drawn(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_label_with_an_emoji_keeps_its_letters() {
        let steps = |label: &str| -> Vec<f32> {
            let source = format!("flowchart LR\n A[{label}] --> B[Next]");
            let RichOutput::Ready {
                labels: Some(labels),
                picture,
                ..
            } = render_rich(&RichKey::mermaid(&source, false))
            else {
                panic!("not drawn: {label}");
            };
            let at = labels.text.find("Done").expect("the word");
            (labels.lines.iter().flat_map(|line| &line.stops))
                .filter(|(_, letter)| (at..at + 4).contains(letter))
                .map(|(x, _)| x * picture.width)
                .collect::<Vec<_>>()
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .collect()
        };
        let (with, alone) = (steps("✅ Done"), steps("Done"));
        assert_eq!((with.len(), alone.len()), (3, 3));
        for (with, alone) in with.iter().zip(&alone) {
            assert!((with - alone).abs() < 0.2, "{with} {alone}");
        }
    }

    #[test]
    fn renders_display_latex_equations_and_matrices() {
        let cases = [
            r"E = mc^2",
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
            r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
        ];
        for expr in cases {
            for dark in [false, true] {
                let out = render_rich(&RichKey::math(expr, dark, 16));
                match out {
                    RichOutput::Ready {
                        picture, height, ..
                    } => {
                        assert!(picture.width > 10.0, "expr={expr}");
                        assert!(height > 8.0, "expr={expr}");
                    }
                    RichOutput::Failed(err) => {
                        panic!("math failed for {expr} (dark={dark}): {err}")
                    }
                }
            }
        }
    }

    #[test]
    fn words_and_line_spacing_in_a_formula_are_drawn_as_written() {
        let size = |source: &str| match render_rich(&RichKey::math(source, false, 16)) {
            RichOutput::Ready {
                picture, height, ..
            } => (picture.width, height),
            RichOutput::Failed(why) => panic!("{source}: {why}"),
        };
        assert!(size(r"\textbf{Total energy}").0 > size(r"\textbf{Totalenergy}").0 + 2.);
        let rows = |space: &str| format!(r"\begin{{aligned}}a&=1\\{space}b&=2\end{{aligned}}");
        assert_eq!(size(&rows("[6pt]")), size(&rows("")));
        assert!(size(r"x=1 \tag{Eq 1}").0 > size(r"x=1 \tag{Eq1}").0);
    }

    #[test]
    fn latex_fence_keeps_document_preambles_as_code() {
        assert!(is_math_fence(Some("math"), r"\sum_{i=1}^n i"));
        assert!(is_math_fence(Some("katex"), r"a^2 + b^2 = c^2"));
        assert!(is_math_fence(Some("latex"), r"\frac{1}{2}"));
        assert!(!is_math_fence(
            Some("latex"),
            "\\documentclass{article}\n\\begin{document}\nHi\n\\end{document}"
        ));
        assert!(!is_math_fence(Some("rust"), "let x = 1;"));
    }
}

#[test]
fn unusually_wide_equations_respect_the_render_limit() {
    let output = rasterize_generated_svg(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="32000" height="40"/>"#,
        RichKind::Math,
    );
    let RichOutput::Ready { picture, .. } = output else {
        panic!("expected a bounded drawing")
    };
    assert!(picture.bytes() <= 4096 * 10 * 4);
}
