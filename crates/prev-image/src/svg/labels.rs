//! Text geometry for diagrams the Markdown reader generates itself. The
//! shaped glyphs already exist when we paint the diagram. Keep their caret
//! stops, without a second layout, font lookup, copy of the image or OCR.
use super::Svg;

#[derive(Debug, Default)]
pub struct DiagramText {
    pub text: String,
    pub lines: Vec<DiagramLine>,
}

/// Coordinates are fractions of the diagram. A stop is an x position and
/// the corresponding byte boundary in DiagramText::text. A ligature such
/// as "fl" has two stops, even though it contains two characters.
#[derive(Debug)]
pub struct DiagramLine {
    pub top: f32,
    pub bottom: f32,
    pub stops: Vec<(f32, usize)>,
}

impl Svg {
    pub fn diagram_text(&self) -> DiagramText {
        let mut labels = DiagramText::default();
        labels.collect(self.tree.root(), self.size());
        labels
    }
}

impl DiagramText {
    fn collect(&mut self, group: &usvg::Group, size: (f32, f32)) {
        if group.opacity().get() == 0. {
            return;
        }
        for node in group.children() {
            match node {
                usvg::Node::Group(child) => self.collect(child, size),
                usvg::Node::Text(label) => self.label(label, size),
                _ => {}
            }
        }
    }

    fn label(&mut self, label: &usvg::Text, (w, h): (f32, f32)) {
        let transform = label.abs_transform();
        let spans = label.layouted();
        // Mermaid emits one horizontal run per line. Leave more complex
        // arrangements as artwork rather than guessing which text to copy.
        if transform.kx != 0.
            || transform.ky != 0.
            || transform.sx <= 0.
            || transform.sy <= 0.
            || spans.len() != label.chunks().len()
        {
            return;
        }
        let Some(first) = spans.first().and_then(|s| s.positioned_glyphs.first()) else {
            return;
        };
        let Some(last) = spans.last().and_then(|s| s.positioned_glyphs.last()) else {
            return;
        };
        let bounds = label.abs_bounding_box();
        let ascent = transform.pre_concat(first.transform()).ty - bounds.top();
        let descent = bounds.bottom() - transform.pre_concat(last.transform()).ty;
        for (span, chunk) in spans.iter().zip(label.chunks()) {
            if !span.visible || chunk.text().trim().is_empty() {
                continue;
            }
            let Some(glyph) = span.positioned_glyphs.first() else {
                continue;
            };
            let origin = transform.pre_concat(glyph.transform());
            let end = match (chunk.anchor(), chunk.x()) {
                (usvg::TextAnchor::Middle, Some(x)) => {
                    2. * (transform.sx * x + transform.tx) - origin.tx
                }
                (_, _) if spans.len() == 1 => bounds.right(),
                _ => continue,
            };
            let mut stops = Vec::with_capacity(span.positioned_glyphs.len() + 1);
            let mut offset = 0;
            for glyph in &span.positioned_glyphs {
                let p = transform.pre_concat(glyph.transform());
                if (p.ty - origin.ty).abs() > 0.01
                    || glyph.text.is_empty()
                    || !chunk.text()[offset..].starts_with(&glyph.text)
                {
                    break;
                }
                stops.push((p.tx / w, self.text.len() + offset));
                offset += glyph.text.len();
            }
            stops.push((end / w, self.text.len() + offset));
            if offset != chunk.text().len() || stops.windows(2).any(|p| p[1].0 <= p[0].0) {
                continue;
            }
            self.lines.push(DiagramLine {
                top: (origin.ty - ascent) / h,
                bottom: (origin.ty + descent) / h,
                stops,
            });
            self.text.push_str(chunk.text());
            self.text.push('\n');
        }
    }
}
