//! Replay the real canvas with disposable pages.
use super::lookup_tests::two_page_pdf_with_word;
use super::*;
use iced::advanced::renderer::Headless;
use iced_runtime::user_interface::{Cache, State as UiState, UserInterface};
use std::time::Instant;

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

    fn draw(&mut self, v: &PdfViewer) {
        let mut ui = UserInterface::build(
            Element::new(PageCanvas::new(v, |m| m, false)),
            Size::new(700., 600.),
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        ui.draw(
            &mut self.renderer,
            &Theme::Light,
            &renderer::Style {
                text_color: Color::BLACK,
            },
            Cursor::Unavailable,
        );
        self.cache = ui.into_cache();
    }

    fn pixels(&mut self, v: &PdfViewer) -> Vec<u8> {
        self.draw(v);
        self.renderer
            .screenshot(Size::new(1400, 1200), 2., Color::WHITE)
    }

    fn input(
        &mut self,
        v: &mut PdfViewer,
        event: mouse::Event,
        pos: Option<iced::Point>,
    ) -> (UiState, usize) {
        let mut ui = UserInterface::build(
            Element::new(PageCanvas::new(v, |m| m, false)),
            Size::new(700., 600.),
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let mut messages = vec![];
        let (state, _) = ui.update(
            &[Event::Mouse(event)],
            pos.map_or(Cursor::Unavailable, Cursor::Available),
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        let mut count = 0;
        for msg in messages {
            count += usize::from(matches!(
                msg,
                PdfMessage::Drag { .. } | PdfMessage::Release { .. }
            ));
            let _ = v.update(msg);
        }
        (state, count)
    }
}

fn zoomed_pen(zoom: f32) -> (tempfile::TempDir, PdfViewer, Rig) {
    let (dir, mut v) = two_page_pdf_with_word();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(zoom)));
    v.edit.tool = Tool::Draw;
    v.edit.tools.pen_color = [224, 28, 18];
    v.edit.tools.pen_width = 4.;
    (dir, v, Rig::new())
}

fn start(v: &mut PdfViewer, x: f32, y: f32) {
    let _ = v.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
}

#[test]
fn live_ink_edge_clipping_reentry_next_sheet_isolation_and_cancel() {
    // 1. Live ink flows off-page and re-enters without smearing the edge or gutter.
    let (_dir, mut v, mut rig) = zoomed_pen(0.5);
    let area = v.layout.page_area(0).unwrap();
    let (x, y) = (area.x.round(), (area.y + 90.).round());
    assert!(x > 50.);
    let red = |p: &[u8], dx: f32, dy: f32| {
        let i = (((y + dy) * 2.) as usize * 1400 + ((x + dx) * 2.) as usize) * 4;
        p[i] > 170 && p[i + 1] < 85 && p[i + 2] < 85
    };
    start(&mut v, x + 80., y);
    let _ = v.update(PdfMessage::Drag { x: x - 25., y });
    let live = rig.pixels(&v);
    assert!(red(&live, 1., 0.) && !red(&live, -10., 0.));
    for (dx, dy) in [(-30., 0.), (-32., 42.), (-30., 80.), (0., 80.), (35., 80.)] {
        let _ = v.update(PdfMessage::Drag {
            x: x + dx,
            y: y + dy,
        });
    }
    let live = rig.pixels(&v);
    assert!(red(&live, 32., 80.) && !red(&live, 0., 42.));
    let _ = v.update(PdfMessage::Release {
        x: x + 57.,
        y: y + 80.,
    });
    let pending = rig.pixels(&v);
    assert!(red(&pending, 55., 80.) && !red(&pending, -10., 0.));
    assert_eq!(
        (v.pending_overlays(0).count(), v.pending_overlays(1).count()),
        (1, 0)
    );

    // 2. Live ink never spills into the next sheet or reuses a cancelled path.
    let (_dir, mut v, mut rig) = zoomed_pen(0.4);
    let (top, below) = (
        v.layout.page_area(0).unwrap(),
        v.layout.page_area(1).unwrap(),
    );
    let (x, y) = ((top.x + 120.).round(), (top.y + top.height).round());
    let (start_y, under) = (y - 153., below.y + 19.);
    let blank = rig.pixels(&v);
    assert!(under < 590.);
    start(&mut v, x, start_y);
    for i in 1..=200 {
        let _ = v.update(PdfMessage::Drag {
            x,
            y: start_y + i as f32,
        });
    }
    let ink = rig.pixels(&v);
    let px = |py: f32| (py.round() as usize * 2 * 1400 + x as usize * 2) * 4;
    assert_ne!(
        ink[px(y - 4.)..px(y - 4.) + 3],
        blank[px(y - 4.)..px(y - 4.) + 3]
    );
    assert_eq!(
        &ink[px(under)..px(under) + 3],
        &blank[px(under)..px(under) + 3]
    );
    let _ = v.update(PdfMessage::CancelPress);
    assert!(v.live_ink().is_none());
    start(&mut v, x + 50., start_y);
    let _ = v.update(PdfMessage::Drag {
        x: x + 50.,
        y: y - 12.,
    });
    let replacement = rig.pixels(&v);
    assert_eq!(
        &replacement[px(y - 40.)..px(y - 40.) + 3],
        &blank[px(y - 40.)..px(y - 40.) + 3]
    );
    let _ = v.update(PdfMessage::CancelPress);
    assert_eq!(v.pending_overlays(0).count(), 0);
}

#[test]
fn live_ink_long_stroke_and_window_exit_redraw() {
    // 1. Long 4,000-sample stroke preserves endpoint precision.
    let (_dir, mut v, mut rig) = zoomed_pen(0.5);
    let area = v.layout.page_area(0).unwrap();
    let point = |i: usize| {
        let t = i as f32 * 0.017;
        (
            area.x + 185. + 119. * t.sin(),
            area.y + 180. + 100. * (t * 1.31).sin(),
        )
    };
    start(&mut v, point(0).0, point(0).1);
    let mut done = 0;
    for n in [100, 1000, 4000] {
        for i in done + 1..n {
            let (x, y) = point(i);
            let _ = v.update(PdfMessage::Drag { x, y });
        }
        rig.draw(&v);
        for i in n..n + 5 {
            let (x, y) = point(i);
            let _start = Instant::now();
            let _ = v.update(PdfMessage::Drag { x, y });
            rig.draw(&v);
        }
        done = n + 4;
    }
    let (x, y) = point(done);
    let _ = v.update(PdfMessage::Release { x, y });
    let Kind::Ink(strokes) = &v.pending_overlays(0).next().unwrap().kind else {
        panic!("missing ink")
    };
    assert!(strokes[0].len() > 4000);
    let (px, py) = v
        .layout
        .to_document(0, *strokes[0].last().unwrap())
        .unwrap();
    assert!((px - x).abs() < 0.01 && (py - y).abs() < 0.01);

    // 2. Canvas requests next frame on drag and finishes stroke only once on CursorLeft.
    let (_dir, mut v, mut rig) = zoomed_pen(0.5);
    let area = v.layout.page_area(0).unwrap();
    let p = iced::Point::new(area.x + 62., area.y + 77.);
    let q = iced::Point::new(area.x - 23., area.y + 110.);
    rig.input(
        &mut v,
        mouse::Event::ButtonPressed(mouse::Button::Left),
        Some(p),
    );
    let (state, count) = rig.input(&mut v, mouse::Event::CursorMoved { position: q }, Some(q));
    assert_eq!(count, 1);
    assert!(matches!(
        state,
        UiState::Updated {
            redraw_request: window::RedrawRequest::NextFrame,
            ..
        }
    ));
    assert_eq!(
        rig.input(&mut v, mouse::Event::CursorMoved { position: q }, Some(q))
            .1,
        0
    );
    let (page, ink, _) = v.live_ink().unwrap();
    assert!(page == 0 && ink.curve.last().unwrap().x < 0.);
    assert_eq!(rig.input(&mut v, mouse::Event::CursorLeft, None).1, 1);
    assert!(v.live_ink().is_none());
    assert_eq!(
        rig.input(
            &mut v,
            mouse::Event::ButtonReleased(mouse::Button::Left),
            None
        )
        .1,
        0
    );
    assert_eq!(v.pending_overlays(0).count(), 1);
}
