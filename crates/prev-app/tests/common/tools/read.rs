pub(crate) use prev_app::app::tools::read::*;
use prev_pdf::annotation::{self, Annotation, TextMarkup};
use prev_pdf::engine::{LinkTarget, OutlineItem};
use prev_pdf::geometry::Rect;
use serde_json::json;

#[cfg(test)]
mod tests {
    use super::*;
    use prev_pdf::geometry::Point;

    #[test]
    fn annotations_read_as_agents_name_them() {
        let mut highlight = Annotation::new(
            "a1",
            annotation::Kind::Markup {
                style: TextMarkup::Highlight,
                quads: Vec::new(),
            },
            Rect::new(10.04, 20.0, 30.0, 40.06),
        );
        highlight.style.color = Some(annotation::Rgb::from_rgb8(255, 204, 0));
        highlight.contents = "Check this".to_owned();
        let entry = annotation_json(2, &highlight);
        assert_eq!(entry["page"], 3);
        assert_eq!(entry["type"], "highlight");
        assert_eq!(entry["box"], json!([10.0, 20.0, 30.0, 40.1]));
        assert_eq!(entry["color"], "#ffcc00");
        assert_eq!(entry["text"], "Check this");
        let note = Annotation::new("a2", annotation::Kind::FreeText, Rect::default());
        assert_eq!(annotation_json(0, &note)["type"], "text_box");
        assert!(annotation_json(0, &note).get("text").is_none());
    }

    #[test]
    fn outline_entries_give_pages_from_one() {
        let outline = vec![OutlineItem {
            title: "Intro".to_owned(),
            target: Some(LinkTarget::Page {
                index: 0,
                point: Some(Point::new(0.0, 0.0)),
            }),
            children: vec![OutlineItem {
                title: "Web".to_owned(),
                target: Some(LinkTarget::Uri("https://example.com".to_owned())),
                children: Vec::new(),
            }],
        }];
        assert_eq!(
            outline_json(&outline),
            json!([{ "title": "Intro", "page": 1, "children": [{ "title": "Web" }] }])
        );
    }
}
