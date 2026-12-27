pub(crate) use prev_app::app::tools::markup::*;
use prev_pdf::annotation::Rgb;
use prev_pdf::geometry::{Quad, Rect};
use prev_pdf::text::TextLayout;

#[cfg(test)]
mod tests {
    use super::*;
    use prev_pdf::text::{TextChar, TextLine};

    #[test]
    fn colors_read_from_hex() {
        assert_eq!(color("#ff0000").unwrap(), Some(Rgb::from_rgb8(255, 0, 0)));
        assert_eq!(color("00ff7f").unwrap(), Some(Rgb::from_rgb8(0, 255, 127)));
        assert_eq!(color("none").unwrap(), None);
        assert!(color("#ff00").is_err());
        assert_eq!(
            color("Red").unwrap(),
            Some(Rgb::from_rgb8(0xe0, 0x1b, 0x24))
        );
        assert!(color("teal-ish").is_err());
    }

    #[test]
    fn whole_words_leave_longer_words_alone() {
        let line = |text: &str, y: f32| TextLine {
            bounds: Rect::new(0.0, y, 200.0, y + 10.0),
            chars: text
                .chars()
                .enumerate()
                .map(|(index, character)| TextChar {
                    character,
                    quad: Quad::from(Rect::new(
                        index as f32 * 5.0,
                        y,
                        index as f32 * 5.0 + 5.0,
                        y + 10.0,
                    )),
                })
                .collect(),
        };
        let layout = TextLayout {
            lines: vec![
                line("Heat waves and Heatmaster.", 0.0),
                line("the heat", 20.0),
            ],
        };
        let found = find_words(&layout, "heat");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].bounds(), Rect::new(0.0, 0.0, 20.0, 10.0));
        assert_eq!(found[1].bounds(), Rect::new(20.0, 20.0, 40.0, 30.0));
        assert_eq!(find_words(&layout, "heat waves").len(), 1);

        let layout = TextLayout {
            lines: vec![line("La İzmir ve İ", 0.0)],
        };
        for (text, places) in [
            ("İzmir", vec![Rect::new(15.0, 0.0, 40.0, 10.0)]),
            ("i\u{307}zmir", vec![Rect::new(15.0, 0.0, 40.0, 10.0)]),
            ("İ", vec![Rect::new(60.0, 0.0, 65.0, 10.0)]),
            ("ve", vec![Rect::new(45.0, 0.0, 55.0, 10.0)]),
            ("i", vec![]),
            ("zmir", vec![]),
        ] {
            let found: Vec<_> = find_words(&layout, text).iter().map(Quad::bounds).collect();
            assert_eq!(found, places, "{text}");
        }
    }

    #[test]
    fn text_in_a_box_is_marked_line_by_line() {
        let glyph = |character, x: f32, y: f32| TextChar {
            character,
            quad: Quad::from(Rect::new(x, y, x + 5.0, y + 10.0)),
        };
        let line = |text: &str, y: f32| TextLine {
            bounds: Rect::new(0.0, y, 100.0, y + 10.0),
            chars: text
                .chars()
                .enumerate()
                .map(|(index, character)| glyph(character, index as f32 * 5.0, y))
                .collect(),
        };
        let layout = TextLayout {
            lines: vec![
                line("total due", 0.0),
                line("paid", 20.0),
                line("later", 40.0),
            ],
        };
        let (quads, text) = text_in(&layout, Rect::new(0.0, 0.0, 25.0, 31.0));
        assert_eq!(text, "total\npaid");
        assert_eq!(quads.len(), 2);
        assert_eq!(quads[0].bounds(), Rect::new(0.0, 0.0, 25.0, 10.0));
        // A box that clips the bottom of a line still takes it, but not
        // one that only grazes it.
        assert_eq!(
            text_in(&layout, Rect::new(0.0, 0.0, 25.0, 46.0)).1,
            "total\npaid\nlater"
        );
        assert_eq!(
            text_in(&layout, Rect::new(0.0, 0.0, 25.0, 42.0)).1,
            "total\npaid"
        );
    }
}
