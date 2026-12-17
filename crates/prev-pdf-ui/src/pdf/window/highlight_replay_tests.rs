//! Real Highlighter input, viewer updates, canvas drawing and PDF worker.
pub(super) mod edits;

use super::{PdfMessage, PdfViewer, Zoom};
use crate::pdf::{
    canvas::PageCanvas,
    markup::Tool,
    test_fixtures as fixture,
    viewer::{
        SharedDisplay,
        editing::{self, EditMessage},
    },
};
use iced::{
    Color, Element, Task, Theme,
    advanced::renderer::{Headless, Style},
    futures::{StreamExt, executor::block_on},
    mouse::{Button, Cursor, Event},
};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev_pdf::{
    annotation::{Annotation, Kind, TextMarkup},
    geometry::{Point, Rect},
    mupdf_engine::MupdfEngine,
    worker::{DocumentHandle, Edit, Edited, Opened, RenderPool, flatten},
};
use std::fmt::Write;
use std::sync::Arc;

const MOVES: usize = 96;
const VIEW: iced::Size = iced::Size::new(900., 900.);

fn fixture_pdf() -> Vec<u8> {
    let mut content = String::new();
    for line in 0..60 {
        let y = 792 - 44 - line * 12;
        writeln!(content, "BT /F1 10 Tf 36 {y} Td ({line:03} Students compared the observed rate with the prediction and explained the difference in a graph.) Tj ET").unwrap();
    }
    fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [] >>".to_vec(),
        fixture::stream_object("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

pub(super) struct Canvas {
    renderer: iced::Renderer,
    cache: Cache,
    scroll: Option<iced::widget::Id>,
}

impl Canvas {
    fn new() -> Self {
        Self {
            renderer: block_on(iced::Renderer::new(
                crate::ui::font::TEXT,
                iced::Pixels(14.),
                Some("tiny-skia"),
            ))
            .unwrap(),
            cache: Cache::default(),
            scroll: None,
        }
    }

    pub(super) fn scrolled(viewer: &PdfViewer) -> Self {
        let mut canvas = Self::new();
        let id = iced::widget::Id::unique();
        canvas.scroll = Some(id.clone());
        let mut ui = canvas.build(viewer);
        let at = viewer.view.drawn();
        let mut op = iced::advanced::widget::operation::scrollable::scroll_to(
            id,
            iced::widget::scrollable::AbsoluteOffset {
                x: Some(at.x),
                y: Some(at.y),
            },
        );
        ui.operate(&canvas.renderer, &mut op);
        canvas.cache = ui.into_cache();
        canvas
    }

    fn build<'a>(
        &mut self,
        v: &'a PdfViewer,
    ) -> UserInterface<'a, PdfMessage, Theme, iced::Renderer> {
        let page = PageCanvas::new(v, |m| m, true);
        let (root, size) = if let Some(id) = &self.scroll {
            (
                Element::new(
                    iced::widget::scrollable(page)
                        .id(id.clone())
                        .width(iced::Length::Fill)
                        .height(iced::Length::Fill),
                ),
                iced::Size::new(v.view.width, v.view.height),
            )
        } else {
            (Element::new(page), VIEW)
        };
        UserInterface::build(
            root,
            size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        )
    }

    fn input(&mut self, v: &mut PdfViewer, event: Event, pos: iced::Point) -> Task<PdfMessage> {
        self.pointer(v, event, pos)
            .map_or_else(Task::none, |m| v.update(m))
    }

    pub(super) fn pointer(
        &mut self,
        v: &PdfViewer,
        event: Event,
        pos: iced::Point,
    ) -> Option<PdfMessage> {
        let moved = matches!(event, Event::CursorMoved { .. });
        let mut ui = self.build(v);
        let mut messages = vec![];
        let _ = ui.update(
            &[iced::Event::Mouse(event)],
            Cursor::Available(pos),
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        if messages.is_empty() && moved {
            return None;
        }
        assert_eq!(messages.len(), 1, "{messages:?}");
        messages.pop()
    }

    fn draw(&mut self, v: &PdfViewer, pos: iced::Point) {
        let mut ui = self.build(v);
        ui.draw(
            &mut self.renderer,
            &Theme::Light,
            &Style {
                text_color: Color::BLACK,
            },
            Cursor::Available(pos),
        );
        self.cache = ui.into_cache();
    }

    fn pixels(&mut self) -> Vec<u8> {
        self.renderer
            .screenshot(iced::Size::new(1800, 1800), 2., Color::WHITE)
    }
}

fn drain(v: &mut PdfViewer, task: Task<PdfMessage>) {
    let Some(mut replies) = iced_runtime::task::into_stream(task) else {
        return;
    };
    while let Some(action) = block_on(replies.next()) {
        if let iced_runtime::Action::Output(msg) = action {
            let next = v.update(msg);
            drain(v, next);
        }
    }
}

fn position(v: &PdfViewer, row: usize, fraction: f32) -> iced::Point {
    let b = v.texts[&0].lines[row].bounds;
    let (x, y) = v
        .layout
        .to_document(0, Point::new(b.x0 + fraction * b.width(), b.center().y))
        .unwrap();
    assert!(
        x > v.view.x + 6.
            && x < v.view.x + v.view.width - 6.
            && y > v.view.y + 6.
            && y < v.view.y + v.view.height - 6.
    );
    iced::Point::new(x, y)
}

fn path(v: &PdfViewer, gesture: usize) -> [iced::Point; MOVES + 1] {
    let n = v.texts[&0].lines.len();
    let (a, b) = match gesture {
        0 => (position(v, 5, 0.11), position(v, 5, 0.48)),
        1 => (position(v, 8, 0.18), position(v, 15, 0.82)),
        2 => (position(v, 3, 0.2), position(v, n - 5, 0.88)),
        _ => (position(v, n * 3 / 4, 0.9), position(v, n / 4, 0.07)),
    };
    std::array::from_fn(|i| a + (b - a) * (i as f32 / MOVES as f32))
}

fn document() -> (tempfile::TempDir, PdfViewer) {
    open_document(&fixture_pdf())
}

fn open_document(bytes: &[u8]) -> (tempfile::TempDir, PdfViewer) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("words.pdf");
    prev_store::atomic::write_create_new(&file, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), file);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("locked")
    };
    let mut v = PdfViewer::new(handle, info, RenderPool::new(2));
    v.view.height = VIEW.height;
    v.device_scale = 2.;
    v.live_text_enabled = false;
    let task = v.update(PdfMessage::Zoom(Zoom::FitPage));
    drain(&mut v, task);
    v.edit.tool = Tool::Highlight(TextMarkup::Highlight);
    v.edit.tools.highlight_color = [40, 220, 100];
    (dir, v)
}

fn highlight_between(
    v: &mut PdfViewer,
    p: iced::Point,
    end: iced::Point,
) -> (editing::Sent, Edited) {
    let _ = v.update(PdfMessage::Press {
        x: p.x,
        y: p.y,
        clicks: 1,
        link: None,
    });
    let _ = v.update(PdfMessage::Drag { x: end.x, y: end.y });
    let task = v.update(PdfMessage::Release { x: end.x, y: end.y });
    let mut stream = iced_runtime::task::into_stream(task).expect("highlight sent");
    let Some(iced_runtime::Action::Output(PdfMessage::Edited(sent, Ok(edited)))) =
        block_on(stream.next())
    else {
        panic!("worker did not add highlight")
    };
    (sent, edited)
}

fn highlight(v: &mut PdfViewer, gesture: usize) -> (editing::Sent, Edited) {
    let pts = path(v, gesture);
    highlight_between(v, pts[0], pts[MOVES])
}

#[test]
fn highlighter_preview_lifecycle_text_caching_and_error_recovery() {
    // 1. Draws preview immediately after release and retires it once tiles arrive.
    let (_d1, mut v) = document();
    let mut canvas = Canvas::new();
    let at = position(&v, 5, 0.3);
    let green = |pixels: &[u8]| {
        let (x, y) = ((at.x * 2.) as usize, (at.y * 2.) as usize);
        pixels
            .as_chunks::<{ 1800 * 4 }>()
            .0
            .iter()
            .skip(y - 4)
            .take(9)
            .flat_map(|row| &row.as_chunks::<4>().0[x - 10..=x + 10])
            .filter(|p| p[1].saturating_sub(p[0]) > 40 && p[1].saturating_sub(p[2]) > 25)
            .count()
    };
    canvas.draw(&v, at);
    assert_eq!(green(&canvas.pixels()), 0);
    let (sent, edited) = highlight(&mut v, 0);
    canvas.draw(&v, at);
    assert!(green(&canvas.pixels()) > 30 && v.pending_overlays(0).count() == 1);
    let task = v.update(PdfMessage::Edited(sent, Ok(edited)));
    assert_eq!(v.pending_overlays(0).count(), 1);
    drain(&mut v, task);
    assert!(v.page_tiles_ready(0) && v.pending_overlays(0).count() == 0);
    canvas.draw(&v, at);
    assert!(green(&canvas.pixels()) > 30);

    // 2. Native and OCR text stay cached across sequential highlights, but unseen text edits invalidate it.
    for recognized in [false, true] {
        let (_d, mut v) = document();
        if recognized {
            let text = v.texts[&0].clone();
            let read = v.update(PdfMessage::OcrReady {
                page: 0,
                read_from: SharedDisplay(v.image_display(0).unwrap()),
                result: Ok(Arc::new((*text).clone())),
                manual: true,
            });
            drain(&mut v, read);
        }
        let words = v.texts[&0].clone();
        let (s1, e1) = highlight(&mut v, 0);
        let r1 = v.update(PdfMessage::Edited(s1, Ok(e1)));
        assert!(
            v.is_page_ocr(0) == recognized
                && v.texts.get(&0).is_some_and(|n| Arc::ptr_eq(n, &words))
        );
        let (s2, e2) = highlight(&mut v, 1);
        let r2 = v.update(PdfMessage::Edited(s2, Ok(e2)));
        drain(&mut v, Task::batch([r1, r2]));
        assert!(v.markup[&0].annotations.len() == 2 && v.pending_overlays(0).count() == 0);
    }
    let (_d2, mut v) = document();
    let words = v.texts[&0].clone();
    let mut grade = Annotation::new("grade", Kind::FreeText, Rect::new(60., 750., 400., 790.));
    grade.contents = "Correction accepted".into();
    let _ = flatten(block_on(v.handle.edit(0, Edit::Add(grade, None)))).unwrap();
    let (s, e) = highlight(&mut v, 0);
    let r = v.update(PdfMessage::Edited(s, Ok(e)));
    drain(&mut v, r);
    assert!(
        !Arc::ptr_eq(&words, &v.texts[&0]) && !v.texts[&0].search("Correction accepted").is_empty()
    );

    // 3. Reversed replies, rejected edits, undo, and unreadable snapshots never leave stale previews.
    let (_d3, mut v) = document();
    let ((s1, e1), (s2, e2)) = (highlight(&mut v, 0), highlight(&mut v, 1));
    assert_eq!(v.pending_overlays(0).count(), 2);
    let (later, earlier) = (
        v.update(PdfMessage::Edited(s2, Ok(e2))),
        v.update(PdfMessage::Edited(s1, Ok(e1))),
    );
    drain(&mut v, Task::batch([later, earlier]));
    assert!(v.markup[&0].annotations.len() == 2 && v.pending_overlays(0).count() == 0);
    let (s3, _) = highlight(&mut v, 2);
    let _ = v.update(PdfMessage::Edited(s3, Err("rejected edit".into())));
    assert_eq!(v.pending_overlays(0).count(), 0);
    let _ = highlight(&mut v, 3);
    assert_eq!(v.pending_overlays(0).count(), 1);
    let _ = v.update(PdfMessage::Editing(EditMessage::Undo));
    assert_eq!(v.pending_overlays(0).count(), 0);

    let (_d4, mut v) = document();
    let ((s1, e1), (s2, mut e2)) = (highlight(&mut v, 0), highlight(&mut v, 1));
    e2.snapshot = Err(prev_pdf::engine::Error::Engine("unreadable page".into()));
    let (bad, late) = (
        v.update(PdfMessage::Edited(s2, Ok(e2))),
        v.update(PdfMessage::Edited(s1, Ok(e1))),
    );
    drain(&mut v, Task::batch([bad, late]));
    assert!(v.edit.history.labels().undo.is_some() && v.pending_overlays(0).count() == 0);
    assert!(
        v.take_requests()
            .iter()
            .any(|r| matches!(r, crate::pdf::viewer::Request::Notice(_)))
    );
}

#[test]
fn highlighter_tile_compositing_priority_and_canvas_input_ordering() {
    use iced::{widget::image::Handle, window::RedrawRequest};
    use iced_runtime::user_interface::State;

    // 1. Partial tile refresh never double-tints an arrived tile while waiting tiles keep preview.
    let (_d1, mut v) = document();
    let mut canvas = Canvas::new();
    let point = position(&v, 5, 0.3);
    let area = v.layout.page_area(0).unwrap();
    let (tx, ty) = (
        (point.x - area.x) * v.device_scale,
        (point.y - area.y) * v.device_scale,
    );
    let tile = crate::pdf::layout::visible_tiles(&area, &v.view, v.device_scale)
        .into_iter()
        .find(|t| {
            (t.x as f32..t.x as f32 + t.width as f32).contains(&tx)
                && (t.y as f32..t.y as f32 + t.height as f32).contains(&ty)
        })
        .unwrap();
    let waiting = position(&v, 5, 0.46);
    assert!((waiting.x - area.x) * v.device_scale > tile.x as f32 + tile.width as f32 + 10.);
    let sample = |canvas: &mut Canvas, v: &PdfViewer, at: iced::Point| -> Vec<u8> {
        canvas.draw(v, at);
        let px = canvas.pixels();
        let (x, y) = ((at.x * 2.) as usize, (at.y * 2.) as usize);
        (y - 22..=y + 22)
            .flat_map(|r| {
                px[(r * 1800 + x) * 4 - 40..(r * 1800 + x) * 4 + 40]
                    .iter()
                    .copied()
            })
            .collect()
    };
    let blank = sample(&mut canvas, &v, waiting);
    let (sent, edited) = highlight(&mut v, 0);
    let preview = sample(&mut canvas, &v, waiting);
    assert!(preview != blank);
    let mut replies =
        iced_runtime::task::into_stream(v.update(PdfMessage::Edited(sent, Ok(edited)))).unwrap();
    let (mut held, mut one) = (Vec::new(), None);
    while let Some(action) = block_on(replies.next()) {
        if let iced_runtime::Action::Output(msg) = action {
            if matches!(&msg, PdfMessage::Fresh(_, inner) if matches!(&**inner, PdfMessage::TileReady(k, _, Some(_)) if k.x == tile.x && k.y == tile.y))
            {
                one = Some(msg);
            } else {
                held.push(msg);
            }
        }
    }
    let more = v.update(one.unwrap());
    assert!(!v.page_tiles_ready(0) && preview == sample(&mut canvas, &v, waiting));
    let arrived = sample(&mut canvas, &v, point);
    for msg in held {
        let t = v.update(msg);
        drain(&mut v, t);
    }
    drain(&mut v, more);
    assert!(v.page_tiles_ready(0) && arrived == sample(&mut canvas, &v, point));

    // 2. Canvas drag updates selection directly without rebuilding the toolbar; batched events keep order.
    let (_d2, mut v) = document();
    let mut canvas = Canvas::new();
    let pts = path(&v, 3);
    let _ = canvas.input(&mut v, Event::ButtonPressed(Button::Left), pts[0]);
    let layout = v.texts[&0].clone();
    let start = v.layout.hit_nearest(pts[0].x, pts[0].y).unwrap().1;
    for &position in pts.iter().skip(1) {
        let mut ui = canvas.build(&v);
        let mut msgs = vec![];
        let (state, _) = ui.update(
            &[iced::Event::Mouse(Event::CursorMoved { position })],
            Cursor::Available(position),
            &mut canvas.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut msgs,
        );
        canvas.cache = ui.into_cache();
        assert!(
            msgs.is_empty()
                && matches!(
                    state,
                    State::Updated {
                        redraw_request: RedrawRequest::NextFrame,
                        ..
                    }
                )
        );
        let end = v.layout.hit_nearest(position.x, position.y).unwrap().1;
        assert_eq!(
            v.page_selection(0),
            layout.select(start, end).filter(|s| !s.is_empty())
        );
        canvas.draw(&v, position);
    }
    let expected = v.selected_text().unwrap();
    let release = canvas.input(&mut v, Event::ButtonReleased(Button::Left), pts[MOVES]);
    drain(&mut v, release);
    assert!(
        v.markup[&0].annotations.len() == 1 && v.markup[&0].annotations[0].contents == expected
    );

    let (_d3, mut v) = document();
    let mut canvas = Canvas::new();
    let pts = path(&v, 0);
    let mut ui = canvas.build(&v);
    let mut msgs = Vec::new();
    for (ev, pos) in [
        (Event::ButtonPressed(Button::Left), pts[0]),
        (
            Event::CursorMoved {
                position: pts[MOVES],
            },
            pts[MOVES],
        ),
        (Event::ButtonReleased(Button::Left), pts[MOVES]),
    ] {
        let _ = ui.update(
            &[iced::Event::Mouse(ev)],
            Cursor::Available(pos),
            &mut canvas.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut msgs,
        );
    }
    drop(ui);
    assert!(matches!(
        msgs.as_slice(),
        [
            PdfMessage::Press { .. },
            PdfMessage::Drag { .. },
            PdfMessage::Release { .. }
        ]
    ));
    for msg in msgs {
        let t = v.update(msg);
        drain(&mut v, t);
    }
    assert!(
        v.markup[&0].annotations.len() == 1
            && v.markup[&0].annotations[0].contents.contains("observed")
    );

    // 3. Every tile matches a fresh render after all 4 gestures, and bottom marks schedule first.
    let (_d4, mut v) = document();
    let tiles =
        crate::pdf::layout::visible_tiles(&v.layout.page_area(0).unwrap(), &v.view, v.device_scale);
    assert!(tiles.len() >= 6);
    for gesture in [0, 1, 3, 2] {
        let (s, e) = highlight(&mut v, gesture);
        let t = v.update(PdfMessage::Edited(s, Ok(e)));
        drain(&mut v, t);
        assert!(v.page_tiles_ready(0) && v.pending_overlays(0).count() == 0);
        let display = v.image_display(0).unwrap();
        for &tile in &tiles {
            let Handle::Rgba { pixels, .. } = v.tile(&v.tile_key(0, &tile)).unwrap() else {
                panic!()
            };
            assert_eq!(
                pixels.as_ref(),
                display
                    .render(v.render_scale(), tile)
                    .unwrap()
                    .pixels
                    .as_slice(),
                "gesture {gesture} {tile:?}"
            );
        }
    }

    let (_d5, mut v) = document();
    let area = v.layout.page_area(0).unwrap();
    let normal = crate::pdf::layout::visible_tiles(&area, &v.view, v.device_scale);
    let (start, end) = (position(&v, 53, 0.78), position(&v, 53, 0.89));
    let (s, e) = highlight_between(&mut v, start, end);
    let task = v.update(PdfMessage::Edited(s, Ok(e)));
    let requested = v.tiles_to_render(0, &area);
    assert!(requested.len() == normal.len() && normal.iter().all(|t| requested.contains(t)));
    let (mx, my, first) = (
        (start.x - area.x) * v.device_scale,
        (start.y - area.y) * v.device_scale,
        requested[0],
    );
    assert!((first.x as f32..first.x as f32 + first.width as f32).contains(&mx));
    assert!((first.y as f32..first.y as f32 + first.height as f32).contains(&my));
    drain(&mut v, task);
    assert!(v.page_tiles_ready(0) && v.tiles_to_render(0, &area) == normal);
}
