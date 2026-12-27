//! A sticky note's hover preview through the real canvas, drawn headless
//!: it opens only near the pin, and once open stays while the
//! pointer wobbles just past the pin or crosses the gap to the preview.
use super::lookup_tests::two_page_pdf_with_word;
use super::*;
use iced::advanced::renderer::Headless;
use iced_runtime::user_interface::{Cache, UserInterface};
use prev_pdf::annotation::Annotation;
use prev_pdf::geometry::{Point, Rect};

const SIZE: Size = Size::new(700., 600.);

struct Rig {
    cache: Cache,
    renderer: iced::Renderer,
}

impl Rig {
    fn new() -> Self {
        Self {
            cache: Cache::default(),
            renderer: iced::futures::executor::block_on(iced::Renderer::new(
                crate::ui::font::TEXT,
                iced::Pixels(14.),
                Some("tiny-skia"),
            ))
            .unwrap(),
        }
    }

    /// Moves the pointer to `at` and draws the canvas, as a window does.
    /// The preview's dark fill stands out on the white page.
    fn hover(&mut self, v: &PdfViewer, at: iced::Point) -> Vec<u8> {
        self.hover_in(v, at, &Theme::Dark)
    }

    fn hover_in(&mut self, v: &PdfViewer, at: iced::Point, theme: &Theme) -> Vec<u8> {
        let cursor = Cursor::Available(at);
        let mut ui = UserInterface::build(
            Element::new(PageCanvas::new(v, |m| m, false)),
            SIZE,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let mut messages = Vec::new();
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::CursorMoved { position: at })],
            cursor,
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        ui.draw(
            &mut self.renderer,
            theme,
            &renderer::Style {
                text_color: Color::BLACK,
            },
            cursor,
        );
        self.cache = ui.into_cache();
        self.renderer
            .screenshot(Size::new(1400, 1200), 2., Color::WHITE)
    }
}

#[test]
fn a_note_preview_stays_while_the_pointer_heads_for_it_and_wobbles_at_the_pin() {
    let (_dir, mut v) = two_page_pdf_with_word();
    // At 60 %, a few points open between where the pin stops opening its
    // preview and the preview's bottom edge.
    let _ = v.update(PdfMessage::Zoom(Zoom::To(0.6)));
    v.edit.tool = Tool::Select;
    // A 14 pt pin at (300, 300) on the first page.
    let mut note = Annotation::new("pin", Kind::Note, Rect::new(293., 293., 307., 307.));
    note.contents = "Good work".into();
    v.markup.insert(
        0,
        prev_pdf::worker::PageMarkup {
            annotations: vec![note],
            fields: Vec::new(),
        }
        .into(),
    );
    let (x, y) = v.layout.to_document(0, Point::new(300., 300.)).unwrap();
    let pin = iced::Point::new(x, y);
    let scale = super::super::layout::points_to_pixels(v.layout.zoom);
    // The pin's half width on screen, and where the pointer stops opening it.
    let half = 7. * scale;
    let opens = half + markup::HIT_SLOP;
    assert!(opens < 14., "the preview sits 14 pt past the pin's centre");
    // The preview's box, centred over the pin, about 73 pt wide and 27 or
    // 42 pt tall, its bottom 14 pt above the pin's centre.
    let (left, right) = ((pin.x - 30.) * 2., (pin.x + 30.) * 2.);
    let (top, bottom) = ((pin.y - 14. - 25.) * 2., (pin.y - 14. - 2.) * 2.);
    let mut rig = Rig::new();
    let away = rig.hover(&v, iced::Point::new(pin.x, pin.y + 120.));
    let preview = |pixels: &[u8]| {
        let mut changed = 0;
        for py in top as usize..bottom as usize {
            for px in left as usize..right as usize {
                let i = (py * 1400 + px) * 4;
                if pixels[i..i + 3] != away[i..i + 3] {
                    changed += 1;
                }
            }
        }
        changed > 200
    };
    assert!(!preview(&away), "no preview with the pointer away");
    assert!(
        preview(&rig.hover(&v, pin)),
        "the preview opens over the pin"
    );

    // Up across the gap between the pin and the preview, and over the
    // preview itself, it stays.
    let gap = iced::Point::new(pin.x, pin.y - (opens + 14.) / 2.);
    assert!(gap.y < pin.y - opens && gap.y > pin.y - 14.);
    assert!(
        preview(&rig.hover(&v, gap)),
        "the preview stays across the gap"
    );
    let over = iced::Point::new(pin.x + 20., pin.y - 26.);
    assert!(
        preview(&rig.hover(&v, over)),
        "the preview stays under the pointer"
    );
    // Beside the preview, away from the pin, it goes.
    assert!(!preview(
        &rig.hover(&v, iced::Point::new(pin.x + 60., pin.y - 26.))
    ));

    // A wobble 2 pt past where it opens keeps it; once gone, the same place
    // does not bring it back until the pointer is near the pin again.
    assert!(preview(&rig.hover(&v, pin)));
    let wobble = iced::Point::new(pin.x + opens + 2., pin.y);
    assert!(
        preview(&rig.hover(&v, wobble)),
        "a wobble at the pin's edge keeps it"
    );
    assert!(!preview(&rig.hover(
        &v,
        iced::Point::new(pin.x + half + NOTE_KEEP + 3., pin.y)
    )));
    assert!(
        !preview(&rig.hover(&v, wobble)),
        "it opens only near the pin"
    );
    assert!(preview(
        &rig.hover(&v, iced::Point::new(pin.x + opens - 1., pin.y))
    ));
}

#[test]
fn every_word_of_a_note_preview_stays_inside_its_bubble() {
    let (_dir, mut v) = two_page_pdf_with_word();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(0.6)));
    v.edit.tool = Tool::Select;
    let (x, y) = v.layout.to_document(0, Point::new(300., 300.)).unwrap();
    let pin = iced::Point::new(x, y);
    let scale = super::super::layout::points_to_pixels(v.layout.zoom);
    let mapping = Mapping {
        origin: iced::Point::new(x - 300. * scale, y - 300. * scale),
        scale,
    };
    let outlined_pin = 13.;
    for contents in [
        "Good work",
        "Check:\nunits\naxis labels\nsignificant figures",
        "GREAT WORK! SHOW MORE STEPS WHEN MOVING FROM MMOL TO MG",
        "https://example.edu/docs/sample/report/chapters/a-long-page-about-coastal-field-surveys.html",
        "iiiii lllll iiiii lllll iiiii",
        "a\nb\nc\nd\ne\nf\ng\nh\ni\nj",
    ] {
        let mut note = Annotation::new("pin", Kind::Note, Rect::new(293., 293., 307., 307.));
        note.contents = contents.into();
        let bubble = note_preview(&note, &mapping, SIZE).unwrap().1;
        let page = prev_pdf::worker::PageMarkup {
            annotations: vec![note],
            fields: Vec::new(),
        };
        v.markup.insert(0, page.into());
        let mut rig = Rig::new();
        let away = rig.hover_in(&v, iced::Point::new(20., 20.), &Theme::Light);
        let shown = rig.hover_in(&v, pin, &Theme::Light);
        let ink = |inside: &dyn Fn(iced::Point) -> bool| {
            (0..1400 * 1200)
                .filter(|&i| shown[i * 4..i * 4 + 3] != away[i * 4..i * 4 + 3])
                .filter(|&i| shown[i * 4..i * 4 + 3].iter().all(|&c| c < 130))
                .map(|i| iced::Point::new((i % 1400) as f32 / 2., (i / 1400) as f32 / 2.))
                .filter(|at| at.distance(pin) > outlined_pin && inside(*at))
                .count()
        };
        let room = bubble.shrink(4.);
        assert!(ink(&|at| room.contains(at)) > 60, "{contents:?} shows");
        assert_eq!(ink(&|at| !room.contains(at)), 0, "{contents:?} spills");
        let right = iced::Rectangle {
            x: bubble.x + bubble.width - 26.,
            width: 26.,
            ..bubble
        };
        let one_line = !contents.contains('\n') && bubble.height < 30.;
        assert!(
            !one_line || ink(&|at| right.contains(at)) > 0,
            "{contents:?}"
        );
    }
}
