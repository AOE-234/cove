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
        self.send(v, Event::Mouse(event), pos)
    }

    fn send(
        &mut self,
        v: &mut PdfViewer,
        event: Event,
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
            &[event],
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

    // 3. Another window coming up mid-stroke keeps what was drawn.
    let press = mouse::Event::ButtonPressed(mouse::Button::Left);
    rig.input(&mut v, press, Some(p));
    rig.input(&mut v, mouse::Event::CursorMoved { position: q }, Some(q));
    assert!(v.live_ink().is_some());
    let unfocused = Event::Window(window::Event::Unfocused);
    assert_eq!(rig.send(&mut v, unfocused, Some(q)).1, 1);
    assert!(v.live_ink().is_none());
    assert_eq!(v.pending_overlays(0).count(), 2);
}

type Trace = Vec<(f32, f32)>;

/// Recorded pen paths, in screen points from the page corner: handwritten
/// loops, a check mark and a circled grade. They are replayed at 120 events
/// a second at `speed` points a second, reported in whole screen points as
/// a mouse reports them, and the true path.
fn recorded_path(shape: usize, speed: f32) -> (Trace, Trace) {
    use std::f32::consts::{PI, TAU};
    let curve = |t: f32| match shape {
        0 => {
            let u = t * 5. * TAU;
            (
                40. + 260. * t + 18. * u.sin(),
                100. - 20. * u.cos() - 6. * (u / 2.).sin(),
            )
        }
        1 if t < 0.3 => (20. + 40. * t, 180. + 40. * t),
        1 => (32. + (t - 0.3) / 0.7 * 110., 192. - (t - 0.3) / 0.7 * 90.),
        _ => {
            let a = t * 2.15 * PI;
            (250. + 60. * a.cos() * (1. + 0.05 * t), 260. + 40. * a.sin())
        }
    };
    let truth: Vec<_> = (0..=4000).map(|i| curve(i as f32 / 4000.)).collect();
    let (mut sampled, mut walked, mut next) = (vec![truth[0]], 0., speed / 120.);
    for pair in truth.windows(2) {
        walked += (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
        if walked >= next {
            next += speed / 120.;
            sampled.push(pair[1]);
        }
    }
    sampled.push(*truth.last().unwrap());
    let whole = sampled
        .iter()
        .map(|&(x, y)| (x.round(), y.round()))
        .collect();
    (whole, truth)
}

#[test]
fn recorded_pen_paths_replay_through_the_canvas_and_picture() {
    // Each stroke stays on the pointer's path, which the pointer itself
    // reports up to 0.71 pt off in whole points. How evenly it bends is
    // printed for the record.
    let mut worst = vec![];
    for zoom in [1.0, 2.0] {
        for speed in [300., 700.] {
            let (_dir, mut v, _) = zoomed_pen(zoom);
            v.edit.tools.pen_width = 2.;
            let area = v.layout.page_area(0).unwrap();
            let (x0, y0) = (area.x.round() + 10., area.y.round() + 10.);
            for shape in 0..3 {
                let (path, truth) = recorded_path(shape, speed);
                start(&mut v, x0 + path[0].0, y0 + path[0].1);
                for &(x, y) in &path[1..] {
                    let _ = v.update(PdfMessage::Drag {
                        x: x0 + x,
                        y: y0 + y,
                    });
                }
                // The live tip ends exactly at the pointer: no lag.
                let (_, ink, _) = v.live_ink().unwrap();
                let tip = v.layout.to_document(0, *ink.curve.last().unwrap()).unwrap();
                let end = path.last().unwrap();
                assert!((tip.0 - x0 - end.0).abs() < 0.01 && (tip.1 - y0 - end.1).abs() < 0.01);
                let drawn: Vec<_> = (ink.curve.iter())
                    .map(|&point| {
                        let (x, y) = v.layout.to_document(0, point).unwrap();
                        (x - x0, y - y0)
                    })
                    .collect();
                let (off, bumpy) = (strays(&drawn, &truth), bumps(&drawn));
                eprintln!(
                    "ink zoom {zoom} speed {speed} shape {shape}: strays {off:.2} pt, bumps {bumpy:.1}, path {:.1}",
                    bumps(&truth)
                );
                worst.push((off < 1.5, off, bumpy));
                let _ = v.update(PdfMessage::Release {
                    x: x0 + end.0,
                    y: y0 + end.1,
                });
            }
            assert_eq!(v.pending_overlays(0).count(), 3);
        }
    }
    assert!(worst.iter().all(|w| w.0), "strays: {worst:?}");
}

/// The furthest the drawn line strays from the pointer's path, in points.
fn strays(drawn: &[(f32, f32)], truth: &[(f32, f32)]) -> f32 {
    let near = |p: &(f32, f32)| {
        (truth.iter())
            .map(|q| (p.0 - q.0).hypot(p.1 - q.1))
            .fold(f32::INFINITY, f32::min)
    };
    drawn.iter().map(near).fold(0., f32::max)
}

/// How unevenly the line bends: the change in direction from each point
/// to the next, measured along it every point, summed, in radians.
fn bumps(line: &[(f32, f32)]) -> f32 {
    let mut even = vec![line[0]];
    for &next in &line[1..] {
        let mut at = *even.last().unwrap();
        while (next.0 - at.0).hypot(next.1 - at.1) >= 1. {
            let gap = (next.0 - at.0).hypot(next.1 - at.1);
            at = (at.0 + (next.0 - at.0) / gap, at.1 + (next.1 - at.1) / gap);
            even.push(at);
        }
    }
    let turns: Vec<f32> = (even.windows(3))
        .map(|w| {
            let a = (w[1].1 - w[0].1).atan2(w[1].0 - w[0].0);
            let b = (w[2].1 - w[1].1).atan2(w[2].0 - w[1].0);
            (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
        })
        .collect();
    turns.windows(2).map(|t| (t[1] - t[0]).abs()).sum()
}

#[test]
fn a_highlight_dragged_past_the_window_edge_is_still_made() {
    let (_dir, mut v) = two_page_pdf_with_word();
    let words = v.texts[&1].clone();
    v.texts.insert(0, words);
    v.edit.tool = Tool::Highlight(prev_pdf::annotation::TextMarkup::Highlight);
    let mut rig = Rig::new();
    let at = |v: &PdfViewer, x| {
        let (x, y) = v
            .layout
            .to_document(0, prev_pdf::geometry::Point::new(x, 128.))
            .unwrap();
        iced::Point::new(x - v.view.x, y - v.view.y)
    };
    let (from, out) = (at(&v, 84.), at(&v, 700.));
    let press = mouse::Event::ButtonPressed(mouse::Button::Left);
    let release = mouse::Event::ButtonReleased(mouse::Button::Left);
    rig.input(&mut v, press, Some(from));
    let dragged = mouse::Event::CursorMoved { position: out };
    rig.input(&mut v, dragged, Some(out));
    rig.input(&mut v, mouse::Event::CursorLeft, None);
    rig.input(&mut v, dragged, Some(out));
    rig.input(&mut v, release, Some(out));
    assert!(!v.is_dragging_selection());
    let marks: Vec<_> = v.pending_overlays(0).collect();
    assert_eq!(marks.len(), 1);
    assert!(marks[0].rect.x1 > 300.);
}
