//! Replay the real canvas with disposable pages. Timings include updating
//! and building the frame, not GPU submission or physical display latency.
use super::lookup_tests::two_page_pdf_with_word;
use super::*;
use iced::advanced::renderer::Headless;
use iced_runtime::user_interface::{Cache, UserInterface};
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
}

fn start(v: &mut PdfViewer, x: f32, y: f32) {
    v.edit.tool = Tool::Draw;
    v.edit.tools.pen_color = [224, 28, 18];
    v.edit.tools.pen_width = 4.;
    let _ = v.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
}

#[test]
fn live_ink_flows_off_its_own_page_and_reenters_without_smearing_the_edge() {
    let (_dir, mut v) = two_page_pdf_with_word();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(0.5)));
    let area = v.layout.page_area(0).unwrap();
    let (x, y) = (area.x.round(), (area.y + 90.).round());
    assert!(x > 50.);
    let mut rig = Rig::new();
    let red = |p: &[u8], dx: f32, dy: f32| {
        let i = (((y + dy) * 2.) as usize * 1400 + ((x + dx) * 2.) as usize) * 4;
        p[i] > 170 && p[i + 1] < 85 && p[i + 2] < 85
    };
    start(&mut v, x + 80., y);
    let _ = v.update(PdfMessage::Drag { x: x - 25., y });
    let live = rig.pixels(&v);
    assert!(
        red(&live, 1., 0.),
        "the line must reach the page edge immediately"
    );
    assert!(
        !red(&live, -10., 0.),
        "the gutter must match the finished PDF"
    );
    for (dx, dy) in [(-30., 0.), (-32., 42.), (-30., 80.), (0., 80.), (35., 80.)] {
        let _ = v.update(PdfMessage::Drag {
            x: x + dx,
            y: y + dy,
        });
    }
    let live = rig.pixels(&v);
    assert!(red(&live, 32., 80.), "the pen follows re-entry");
    assert!(
        !red(&live, 0., 42.),
        "do not pin outside motion to the edge"
    );
    let _ = v.update(PdfMessage::Release {
        x: x + 57.,
        y: y + 80.,
    });
    let pending = rig.pixels(&v);
    assert!(
        red(&pending, 55., 80.),
        "preserve the final mouse-up location"
    );
    assert!(!red(&pending, -10., 0.));
    assert_eq!(v.pending_overlays(0).count(), 1);
    assert_eq!(v.pending_overlays(1).count(), 0);
}

#[test]
fn live_ink_long_stroke_replay() {
    let (_dir, mut v) = two_page_pdf_with_word();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(0.5)));
    let area = v.layout.page_area(0).unwrap();
    let mut rig = Rig::new();
    let point = |i: usize| {
        let t = i as f32 * 0.017;
        (
            area.x + 185. + 119. * t.sin(),
            area.y + 180. + 100. * (t * 1.31).sin(),
        )
    };
    start(&mut v, point(0).0, point(0).1);
    let rounds = if std::env::var_os("COVE_INK_MEASURE").is_some() {
        64
    } else {
        5
    };
    let mut done = 0;
    for n in [100, 1000, 4000] {
        for i in done + 1..n {
            let (x, y) = point(i);
            let _ = v.update(PdfMessage::Drag { x, y });
        }
        rig.draw(&v);
        let mut times = Vec::new();
        for i in n..n + rounds {
            let (x, y) = point(i);
            let now = Instant::now();
            let _ = v.update(PdfMessage::Drag { x, y });
            rig.draw(&v);
            times.push(now.elapsed().as_micros());
        }
        done = n + rounds - 1;
        times.sort_unstable();
        eprintln!(
            "ink {n} samples, {rounds} frames: median {} µs, p95 {} µs",
            times[rounds / 2],
            times[rounds * 95 / 100]
        );
    }
    let (x, y) = point(done);
    let _ = v.update(PdfMessage::Release { x, y });
    let mark = v.pending_overlays(0).next().unwrap();
    let Kind::Ink(strokes) = &mark.kind else {
        panic!("missing ink")
    };
    assert!(strokes[0].len() > 4000);
    let end = strokes[0].last().unwrap();
    let (px, py) = v.layout.to_document(0, *end).unwrap();
    assert!((px - x).abs() < 0.01 && (py - y).abs() < 0.01);
}

#[test]
fn live_ink_requests_the_next_frame_and_finishes_only_once_on_window_exit() {
    use iced_runtime::user_interface::State as UiState;

    let (_dir, mut v) = two_page_pdf_with_word();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(0.5)));
    let area = v.layout.page_area(0).unwrap();
    v.edit.tool = Tool::Draw;
    let mut rig = Rig::new();
    let mut input = |v: &mut PdfViewer, event: mouse::Event, pos: Option<iced::Point>| {
        let mut ui = UserInterface::build(
            Element::new(PageCanvas::new(v, |m| m, false)),
            Size::new(700., 600.),
            std::mem::take(&mut rig.cache),
            &mut rig.renderer,
        );
        let mut messages = vec![];
        let (state, _) = ui.update(
            &[Event::Mouse(event)],
            pos.map_or(Cursor::Unavailable, Cursor::Available),
            &mut rig.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        rig.cache = ui.into_cache();
        let mut count = 0;
        for message in messages {
            if matches!(
                message,
                PdfMessage::Drag { .. } | PdfMessage::Release { .. }
            ) {
                count += 1;
            }
            let _ = v.update(message);
        }
        (state, count)
    };
    let p = iced::Point::new(area.x + 62., area.y + 77.);
    input(
        &mut v,
        mouse::Event::ButtonPressed(mouse::Button::Left),
        Some(p),
    );
    let q = iced::Point::new(area.x - 23., area.y + 110.);
    let (state, count) = input(&mut v, mouse::Event::CursorMoved { position: q }, Some(q));
    assert_eq!(count, 1);
    assert!(matches!(
        state,
        UiState::Updated {
            redraw_request: window::RedrawRequest::NextFrame,
            ..
        }
    ));
    assert_eq!(
        input(&mut v, mouse::Event::CursorMoved { position: q }, Some(q)).1,
        0
    );
    let (page, ink, _) = v.live_ink().unwrap();
    assert_eq!(page, 0);
    assert!(ink.curve.last().unwrap().x < 0.);
    assert_eq!(input(&mut v, mouse::Event::CursorLeft, None).1, 1);
    assert!(v.live_ink().is_none());
    assert_eq!(
        input(
            &mut v,
            mouse::Event::ButtonReleased(mouse::Button::Left),
            None
        )
        .1,
        0
    );
    assert_eq!(v.pending_overlays(0).count(), 1);
}

#[test]
fn live_ink_never_spills_into_the_next_sheet_or_reuses_a_cancelled_path() {
    let (_dir, mut v) = two_page_pdf_with_word();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(0.4)));
    let top = v.layout.page_area(0).unwrap();
    let below = v.layout.page_area(1).unwrap();
    let mut rig = Rig::new();
    let x = (top.x + 120.).round();
    let y = (top.y + top.height).round();
    let start_y = y - 153.;
    let under = below.y + 19.;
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
    let pixel = |y: f32| (y.round() as usize * 2 * 1400 + x as usize * 2) * 4;
    assert_ne!(
        ink[pixel(y - 4.)..pixel(y - 4.) + 3],
        blank[pixel(y - 4.)..pixel(y - 4.) + 3]
    );
    assert_eq!(
        &ink[pixel(under)..pixel(under) + 3],
        &blank[pixel(under)..pixel(under) + 3]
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
        &replacement[pixel(y - 40.)..pixel(y - 40.) + 3],
        &blank[pixel(y - 40.)..pixel(y - 40.) + 3]
    );
    let _ = v.update(PdfMessage::CancelPress);
    assert_eq!(v.pending_overlays(0).count(), 0);
}
