use super::*;
use crate::pdf::viewer::editing::EditMessage;
use iced::advanced::widget::operation;
use iced::widget::{container, scrollable};
use iced_runtime::user_interface::{Cache, State as UiState, UserInterface};
use prev_pdf::geometry::{Point, Rect};
use prev_pdf::text::{TextChar, TextLayout, TextLine};

#[derive(Debug, Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "Test messages mirror production canvas events"
)]
enum TestMsg {
    Pdf(PdfMessage),
    Context(f32, f32),
}

pub(super) fn two_page_pdf_with_word() -> (tempfile::TempDir, PdfViewer) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lookup.pdf");
    let bytes = crate::pdf::test_fixtures::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_vec(),
    ]);
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = prev_pdf::worker::DocumentHandle::open(
        std::sync::Arc::new(prev_pdf::mupdf_engine::MupdfEngine),
        path,
    );
    let prev_pdf::worker::Opened::Ready(info) =
        iced::futures::executor::block_on(opened).unwrap().unwrap()
    else {
        panic!("expected unlocked PDF")
    };
    let mut viewer = PdfViewer::new(handle, info, prev_pdf::worker::RenderPool::new(1));
    let _ = viewer.update(PdfMessage::ViewChanged(Area {
        x: 0.0,
        y: 0.0,
        width: 700.0,
        height: 600.0,
    }));
    let chars: Vec<TextChar> = "Aldosterone regulates sodium"
        .chars()
        .enumerate()
        .map(|(i, character)| TextChar {
            character,
            quad: Rect::new(80.0 + i as f32 * 8.0, 120.0, 88.0 + i as f32 * 8.0, 135.0).into(),
        })
        .collect();
    viewer.texts.insert(
        1,
        std::sync::Arc::new(TextLayout {
            lines: vec![TextLine {
                bounds: Rect::new(80.0, 120.0, 304.0, 135.0),
                chars,
            }],
        }),
    );
    (dir, viewer)
}

fn test_renderer() -> iced::Renderer {
    use iced::advanced::renderer::Headless;
    iced::futures::executor::block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(14.0),
        Some("tiny-skia"),
    ))
    .unwrap()
}

struct LookupCanvas {
    renderer: iced::Renderer,
    cache: Cache,
    scroll_id: iced::widget::Id,
    size: Size,
    top_bar: f32,
    sidebar: f32,
    context_menu: bool,
}

impl LookupCanvas {
    fn new(
        viewer: &PdfViewer,
        sidebar: f32,
        top_bar: f32,
        scroll_y: f32,
        context_menu: bool,
    ) -> Self {
        let mut canvas = Self {
            renderer: test_renderer(),
            cache: Cache::default(),
            scroll_id: iced::widget::Id::unique(),
            size: Size::new(sidebar + 700.0, top_bar + 600.0),
            top_bar,
            sidebar,
            context_menu,
        };
        let mut ui = canvas.build(viewer);
        let mut op = operation::scrollable::scroll_to(
            canvas.scroll_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(0.0),
                y: Some(scroll_y),
            },
        );
        ui.operate(&canvas.renderer, &mut op);
        canvas.cache = ui.into_cache();
        canvas
    }

    fn build<'a>(
        &mut self,
        viewer: &'a PdfViewer,
    ) -> UserInterface<'a, TestMsg, Theme, iced::Renderer> {
        let mut canvas = PageCanvas::new(viewer, TestMsg::Pdf, true);
        if self.context_menu {
            canvas.on_context = Some(TestMsg::Context);
        }
        let scroller = scrollable(canvas)
            .id(self.scroll_id.clone())
            .width(iced::Length::Fill)
            .height(iced::Length::Fill);
        let root: Element<'a, TestMsg> = container(scroller)
            .padding(iced::Padding {
                top: self.top_bar,
                right: 0.0,
                bottom: 0.0,
                left: self.sidebar,
            })
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into();
        UserInterface::build(
            root,
            self.size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        )
    }

    fn input(
        &mut self,
        viewer: &PdfViewer,
        point: iced::Point,
        events: &[Event],
    ) -> (Vec<TestMsg>, Vec<iced::event::Status>) {
        let mut ui = self.build(viewer);
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            events,
            Cursor::Available(point),
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        (messages, statuses)
    }

    fn click(
        &mut self,
        viewer: &PdfViewer,
        position: iced::Point,
        button: mouse::Button,
    ) -> (Vec<TestMsg>, Vec<iced::event::Status>) {
        self.input(
            viewer,
            position,
            &[
                Event::Mouse(mouse::Event::CursorMoved { position }),
                Event::Mouse(mouse::Event::ButtonPressed(button)),
                Event::Mouse(mouse::Event::ButtonReleased(button)),
            ],
        )
    }
}

fn canvas_input(
    viewer: &PdfViewer,
    mut cache: Cache,
) -> impl FnMut(iced::Point, &[Event]) -> (UiState, Vec<PdfMessage>) + '_ {
    let mut renderer = test_renderer();
    move |position, events| {
        let root: Element<'_, PdfMessage> = container(
            scrollable(PageCanvas::new(viewer, |m| m, true))
                .width(iced::Length::Fill)
                .height(iced::Length::Fill),
        )
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .into();
        let mut ui = UserInterface::build(
            root,
            Size::new(800., 600.),
            std::mem::take(&mut cache),
            &mut renderer,
        );
        let mut messages = Vec::new();
        let (state, _) = ui.update(
            events,
            Cursor::Available(position),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        (state, messages)
    }
}

#[test]
fn link_snapshot_force_click_and_middle_click_lookup_behavior() {
    use prev_pdf::engine::{Link, LinkTarget};

    // 1. Mouse-down snapshots loaded link; force-click discards release and opens peek instead.
    let (_d1, mut viewer) = two_page_pdf_with_word();
    let (x, y) = viewer.layout.to_document(0, Point::new(55., 55.)).unwrap();
    let pos = iced::Point::new(x, y);
    let link = Link {
        bounds: Rect::new(50., 50., 80., 70.),
        target: LinkTarget::Page {
            index: 1,
            point: None,
        },
    };
    let mut renderer = test_renderer();
    let (left, force) = (
        mouse::Button::Left,
        mouse::Button::Other(winit::platform::force_click::BUTTON),
    );
    let (press, release) = (
        Event::Mouse(mouse::Event::ButtonPressed(left)),
        Event::Mouse(mouse::Event::ButtonReleased(left)),
    );
    let mut raw = |v: &PdfViewer, events: &[Event]| {
        let mut ui = UserInterface::build(
            Element::new(PageCanvas::new(v, |m| m, false)),
            Size::new(700., 600.),
            Cache::default(),
            &mut renderer,
        );
        let mut msgs = Vec::new();
        let _ = ui.update(
            events,
            Cursor::Available(pos),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut msgs,
        );
        msgs
    };
    let msgs = raw(&viewer, &[press.clone(), release.clone()]);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, PdfMessage::Press { link: None, .. }))
    );
    let _ = viewer.update(PdfMessage::LinksReady(0, vec![link]));
    for m in msgs {
        let _ = viewer.update(m);
    }
    assert_eq!(viewer.current, 0);
    let msgs = raw(
        &viewer,
        &[
            press,
            Event::Mouse(mouse::Event::CursorMoved { position: pos }),
            Event::Mouse(mouse::Event::ButtonPressed(force)),
            Event::Mouse(mouse::Event::ButtonReleased(force)),
            release,
        ],
    );
    assert!(msgs.iter().any(|m| matches!(
        m,
        PdfMessage::Press {
            link: Some(LinkTarget::Page { index: 1, .. }),
            ..
        }
    )));
    assert!(!msgs.iter().any(|m| matches!(m, PdfMessage::Release { .. })));
    for m in msgs {
        let _ = viewer.update(m);
    }
    assert!(viewer.current == 0 && viewer.peek.as_ref().unwrap().page == 1);

    // 2. Middle-click on scrolled word looks up without selection/panning/context; controls stay intact.
    let (_d2, viewer) = two_page_pdf_with_word();
    let (sidebar, top_bar, scroll_y) = (180.0_f32, 54.0_f32, 950.0_f32);
    let (doc_x, doc_y) = viewer
        .layout
        .to_document(1, Point::new(110.0, 127.0))
        .unwrap();
    let (_, expected_origin, expected_height) = viewer.word_at(doc_x, doc_y).unwrap();
    let (win_x, win_y) = (sidebar + doc_x, top_bar + doc_y - scroll_y);
    assert!(win_y > top_bar + 10.0 && win_y < top_bar + 590.0);
    let mut canvas = LookupCanvas::new(&viewer, sidebar, top_bar, scroll_y, true);
    let _ = crate::lookup_macos::take_recorded();
    let point = iced::Point::new(win_x, win_y);
    let (msgs, statuses) = canvas.click(&viewer, point, mouse::Button::Middle);
    assert_eq!(statuses[1], iced::event::Status::Captured);
    let calls = crate::lookup_macos::take_recorded();
    let (exp_x, exp_y) = (
        f64::from(win_x + (expected_origin.0 - doc_x)),
        f64::from(win_y + (expected_origin.1 - doc_y)),
    );
    assert!(
        calls.len() == 1
            && calls[0].0 == "Aldosterone"
            && (calls[0].1.0 - exp_x).abs() < 0.01
            && (calls[0].1.1 - exp_y).abs() < 0.01
            && (calls[0].2 - f64::from(expected_height / 1.2)).abs() < 0.01
    );
    assert!(!msgs.iter().any(|m| matches!(
        m,
        TestMsg::Pdf(PdfMessage::Command(_) | PdfMessage::Panning(_) | PdfMessage::Press { .. })
            | TestMsg::Context(_, _)
    )));
    assert!(viewer.selection().is_none() && !viewer.panning() && !viewer.command());

    let (msgs, statuses) = canvas.click(
        &viewer,
        iced::Point::new(sidebar + 20.0, top_bar + 40.0),
        mouse::Button::Middle,
    );
    assert!(
        statuses[1] == iced::event::Status::Captured
            && crate::lookup_macos::take_recorded().is_empty()
    );
    assert!(!msgs.iter().any(|m| matches!(
        m,
        TestMsg::Pdf(PdfMessage::Command(_) | PdfMessage::Panning(_) | PdfMessage::Press { .. })
    )));
    assert!(
        canvas
            .click(&viewer, point, mouse::Button::Left)
            .0
            .iter()
            .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::Press { .. })))
    );
    assert!(canvas.input(&viewer, point, &[Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))]).0.iter().any(|m| matches!(m, TestMsg::Context(cx, cy) if (*cx - doc_x).abs() < 1.0 && (*cy - doc_y).abs() < 1.0)));
    assert!(
        canvas
            .input(
                &viewer,
                point,
                &[
                    Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
                    Event::Mouse(mouse::Event::CursorMoved { position: point }),
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                    Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())),
                ]
            )
            .0
            .iter()
            .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::Panning(true))))
    );
    let _ = crate::lookup_macos::take_recorded();
    assert!(show_lookup_word(
        &viewer,
        doc_x,
        doc_y,
        (f64::from(win_x), f64::from(win_y))
    ));
    let fc = crate::lookup_macos::take_recorded();
    assert!(
        fc.len() == 1
            && fc[0].0 == "Aldosterone"
            && (fc[0].1.0 - exp_x).abs() < 0.01
            && (fc[0].1.1 - exp_y).abs() < 0.01
    );
}

fn look_up_key() -> Event {
    let key = keyboard::Key::Character("d".into());
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyD),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::CTRL | Modifiers::LOGO,
        text: None,
        repeat: false,
    })
}

/// The words looked up with the pointer at `at` over two views of one PDF.
fn looked_up([first, second]: [&PdfViewer; 2], at: iced::Point) -> Vec<String> {
    fn view<'a>(viewer: &'a PdfViewer, pointed: &'a Pointed, pane: Pane) -> Element<'a, TestMsg> {
        scrollable(PageCanvas::new(viewer, TestMsg::Pdf, true).beside(pointed, pane))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
    let pointed = Pointed::default();
    let panes = crate::ui::reading::split::panes(
        [
            view(first, &pointed, Pane::First),
            view(second, &pointed, Pane::Second),
        ],
        prev_store::settings::SplitOrientation::Vertical,
        0.5,
        0,
        None,
        &pointed,
        |_| TestMsg::Context(0., 0.),
    );
    let mut renderer = test_renderer();
    let size = Size::new(1400., 600.);
    let mut ui = UserInterface::build(panes, size, Cache::default(), &mut renderer);
    let _ = crate::lookup_macos::take_recorded();
    let _ = ui.update(
        &[
            Event::Mouse(mouse::Event::CursorMoved { position: at }),
            look_up_key(),
        ],
        Cursor::Available(at),
        &mut renderer,
        &mut iced::advanced::clipboard::Null,
        &mut Vec::new(),
    );
    let words = crate::lookup_macos::take_recorded();
    words.into_iter().map(|(word, ..)| word).collect()
}

#[test]
fn look_up_in_two_views_shows_only_the_word_pointed_at() {
    let (_first, mut first) = two_page_pdf_with_word();
    let (_second, mut second) = two_page_pdf_with_word();
    for viewer in [&mut first, &mut second] {
        viewer.texts.insert(0, viewer.texts[&1].clone());
    }
    let place = |x| first.layout.to_document(0, Point::new(x, 127.)).unwrap();
    let (chosen, other, blank) = (place(110.), place(212.), place(400.));

    first.select_word_at(chosen.0, chosen.1).unwrap();
    let right = |(x, y): (f32, f32)| iced::Point::new(700. + x, y);
    assert_eq!(looked_up([&first, &second], right(other)), ["regulates"]);
    assert!(looked_up([&first, &second], right(blank)).is_empty());
    let left = |(x, y): (f32, f32)| iced::Point::new(x, y);
    assert_eq!(looked_up([&first, &second], left(blank)), ["Aldosterone"]);

    first.replace_selection(None);
    second.select_word_at(chosen.0, chosen.1).unwrap();
    assert_eq!(looked_up([&first, &second], left(other)), ["regulates"]);

    // While a text box is typed in, the key is not for the page under it.
    let _ = first.update(PdfMessage::Editing(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(100., 300.),
        note: false,
    }));
    assert!(first.edit.text.is_some());
    assert!(looked_up([&first, &second], left(other)).is_empty());
}

#[test]
fn middle_click_press_position_peek_ctrl_cmd_d_and_rotated_word_anchors() {
    let (_d1, mut viewer) = two_page_pdf_with_word();
    let (sidebar, top_bar, scroll_y) = (143.0_f32, 61.0_f32, 950.0_f32);
    let (dpx, dpy) = viewer
        .layout
        .to_document(1, Point::new(164.0, 127.0))
        .unwrap();
    let (dax, day) = viewer
        .layout
        .to_document(1, Point::new(180.0, 127.0))
        .unwrap();
    let (wp, exp_origin, _) = viewer.word_at(dpx, dpy).unwrap();
    assert!(wp == "Aldosterone" && viewer.word_at(dax, day).unwrap().0 == "regulates");
    let (press_win, after_win) = (
        iced::Point::new(sidebar + dpx, top_bar + dpy - scroll_y),
        iced::Point::new(sidebar + dax, top_bar + day - scroll_y),
    );
    let mut canvas = LookupCanvas::new(&viewer, sidebar, top_bar, scroll_y, true);

    // 1. Batched move after middle-press still uses press-time position.
    let _ = crate::lookup_macos::take_recorded();
    let (_, statuses) = canvas.input(
        &viewer,
        after_win,
        &[
            Event::Mouse(mouse::Event::CursorMoved {
                position: press_win,
            }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)),
            Event::Mouse(mouse::Event::CursorMoved {
                position: after_win,
            }),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)),
        ],
    );
    assert_eq!(statuses[1], iced::event::Status::Captured);
    let calls = crate::lookup_macos::take_recorded();
    assert!(calls.len() == 1 && calls[0].0 == "Aldosterone");
    assert!(
        (calls[0].1.0 - f64::from(press_win.x + (exp_origin.0 - dpx))).abs() < 0.01
            && (calls[0].1.1 - f64::from(press_win.y + (exp_origin.1 - dpy))).abs() < 0.01
    );

    // 2. Open link peek blocks middle-click inside, dismisses + looks up outside, left-click opens inside.
    let (ax, ay) = viewer
        .layout
        .to_document(1, Point::new(140.0, 260.0))
        .unwrap();
    viewer.links.insert(
        1,
        vec![prev_pdf::engine::Link {
            bounds: Rect::new(120.0, 250.0, 180.0, 270.0),
            target: prev_pdf::engine::LinkTarget::Page {
                index: 0,
                point: None,
            },
        }],
    );
    let _ = viewer.update(PdfMessage::Peek { x: ax, y: ay });
    let peek = viewer.peek.as_mut().unwrap();
    peek.size = (612.0, 180.0);
    peek.image = Some(iced::widget::image::Handle::from_rgba(1, 1, vec![255; 4]));
    let rect = peek_rect(
        &viewer,
        Rectangle::new(
            iced::Point::new(sidebar, top_bar),
            Size::new(viewer.layout.content.width, viewer.layout.content.height),
        ),
        &Rectangle::new(
            iced::Point::new(sidebar, top_bar + scroll_y),
            Size::new(700.0, 600.0),
        ),
    )
    .unwrap();
    let inside = iced::Point::new(
        rect.x + rect.width / 2.0,
        rect.y + rect.height / 2.0 - scroll_y,
    );
    let _ = crate::lookup_macos::take_recorded();
    let (m, s) = canvas.click(&viewer, inside, mouse::Button::Middle);
    assert!(
        s[1] == iced::event::Status::Captured
            && !m
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::OpenPeek)))
            && crate::lookup_macos::take_recorded().is_empty()
    );
    let (m, s) = canvas.click(&viewer, press_win, mouse::Button::Middle);
    assert!(
        s[1] == iced::event::Status::Captured
            && m.iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::Unpeek)))
            && !m
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::OpenPeek)))
    );
    assert_eq!(crate::lookup_macos::take_recorded()[0].0, "Aldosterone");
    assert!(
        canvas
            .click(&viewer, inside, mouse::Button::Left)
            .0
            .iter()
            .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::OpenPeek)))
    );

    // 3. Ctrl+Cmd+D triggers Look Up without pan hand; rotated 0/90/180/270° word & selection anchors agree.
    let (_d2, mut viewer) = two_page_pdf_with_word();
    let (dx, dy) = viewer
        .layout
        .to_document(1, Point::new(110.0, 127.0))
        .unwrap();
    let win_pt = iced::Point::new(sidebar + dx, top_bar + dy - scroll_y);
    let mut canvas = LookupCanvas::new(&viewer, sidebar, top_bar, scroll_y, false);
    let _ = crate::lookup_macos::take_recorded();
    let ctrl_cmd = keyboard::Modifiers::CTRL | keyboard::Modifiers::LOGO;
    let (msgs, statuses) = canvas.input(
        &viewer,
        win_pt,
        &[
            Event::Mouse(mouse::Event::CursorMoved { position: win_pt }),
            Event::Keyboard(keyboard::Event::ModifiersChanged(ctrl_cmd)),
            look_up_key(),
        ],
    );
    assert!(
        statuses[2] == iced::event::Status::Captured
            && !msgs.iter().any(|m| matches!(
                m,
                TestMsg::Pdf(PdfMessage::Command(true) | PdfMessage::Panning(true))
            ))
    );
    assert_eq!(crate::lookup_macos::take_recorded()[0].0, "Aldosterone");

    assert!(
        viewer.select_word_at(dx, dy).as_deref() == Some("Aldosterone")
            && viewer.selection_contains(dx, dy)
            && viewer.selected_text().as_deref() == Some("Aldosterone")
    );
    let (sw, so, sh) = viewer.selection_lookup_anchor().unwrap();
    let (_, wo, _) = viewer.word_at(dx, dy).unwrap();
    assert!(
        sw == "Aldosterone" && sh > 8.0 && (so.0 - wo.0).abs() <= 2.0 && (so.1 - wo.1).abs() <= 2.0
    );

    for deg in [0i32, 90, 180, 270] {
        let rot = |p: Point| -> Point {
            let (rx, ry) = (p.x - 250.0, p.y - 250.0);
            match deg {
                90 => Point::new(250.0 - ry, 250.0 + rx),
                180 => Point::new(250.0 - rx, 250.0 - ry),
                270 => Point::new(250.0 + ry, 250.0 - rx),
                _ => p,
            }
        };
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        );
        let chars: Vec<TextChar> = "Source page 1"
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let (x0, x1) = (120.0 + i as f32 * 16.0, 136.0 + i as f32 * 16.0);
                let quad = prev_pdf::geometry::Quad {
                    ul: rot(Point::new(x0, 234.0)),
                    ur: rot(Point::new(x1, 234.0)),
                    ll: rot(Point::new(x0, 266.0)),
                    lr: rot(Point::new(x1, 266.0)),
                };
                let b = quad.bounds();
                (min_x, min_y, max_x, max_y) = (
                    min_x.min(b.x0),
                    min_y.min(b.y0),
                    max_x.max(b.x1),
                    max_y.max(b.y1),
                );
                TextChar { character, quad }
            })
            .collect();
        let u_pt = chars[2].quad.bounds().center();
        viewer.texts.insert(
            0,
            std::sync::Arc::new(TextLayout {
                lines: vec![TextLine {
                    bounds: Rect::new(min_x, min_y, max_x, max_y),
                    chars,
                }],
            }),
        );
        let (ux, uy) = viewer.layout.to_document(0, u_pt).unwrap();
        let (ww, wo, wh) = viewer.word_at(ux, uy).unwrap();
        assert!(ww == "Source" && viewer.select_word_at(ux, uy).as_deref() == Some("Source"));
        let (sw, so, sh) = viewer.selection_lookup_anchor().unwrap();
        assert!(
            sw == "Source"
                && (wo.0 - so.0).abs() <= 0.5
                && (wo.1 - so.1).abs() <= 0.5
                && (wh - sh).abs() <= 0.5,
            "deg {deg}"
        );
    }
}

#[test]
fn eraser_redraw_coalescing_scroll_cooldown_and_unfocused_guard() {
    // 1. Eraser moves request redraws and plain-scroll cooldown blocks accidental Cmd+wheel zoom.
    let (_d1, mut viewer) = two_page_pdf_with_word();
    viewer.edit.tool = Tool::Eraser;
    let mut input = canvas_input(&viewer, Cache::default());
    let (pt1, pt2) = (
        iced::Point::new(350.0, 220.0),
        iced::Point::new(410.0, 280.0),
    );
    for position in [pt1, pt2] {
        let (state, _) = input(
            position,
            &[Event::Mouse(mouse::Event::CursorMoved { position })],
        );
        assert!(matches!(
            state,
            UiState::Updated {
                redraw_request: window::RedrawRequest::NextFrame,
                ..
            }
        ));
    }
    let (_, msgs) = input(
        pt2,
        &[
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: ScrollDelta::Pixels { x: 0.0, y: -12.0 },
            }),
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: ScrollDelta::Pixels { x: 0.0, y: -10.0 },
            }),
        ],
    );
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, PdfMessage::Zoom(Zoom::By { .. })))
    );

    // 2. Sub-1.5 pt eraser jitter coalesces Drag while scheduling redraws; real moves and Release publish.
    let mut input = canvas_input(&viewer, Cache::new());
    let (start, jitter, moved, end) = (
        iced::Point::new(220.0, 200.0),
        iced::Point::new(220.6, 200.4),
        iced::Point::new(236.0, 208.0),
        iced::Point::new(236.5, 208.2),
    );
    assert!(
        input(
            start,
            &[Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left
            ))]
        )
        .1
        .iter()
        .any(|m| matches!(m, PdfMessage::Press { .. }))
    );
    let (state, msgs) = input(
        jitter,
        &[Event::Mouse(mouse::Event::CursorMoved { position: jitter })],
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, PdfMessage::Drag { .. }))
            && matches!(
                state,
                UiState::Updated {
                    redraw_request: window::RedrawRequest::NextFrame,
                    ..
                }
            )
    );
    assert!(
        input(
            moved,
            &[Event::Mouse(mouse::Event::CursorMoved { position: moved })]
        )
        .1
        .iter()
        .any(|m| matches!(m, PdfMessage::Drag { .. }))
    );
    assert!(
        input(
            end,
            &[Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left
            ))]
        )
        .1
        .iter()
        .any(|m| matches!(m, PdfMessage::Release { .. }))
    );

    // 3. unfocused canvas ignores Force Click and Middle Click.
    {
        let (_dir, mut viewer) = two_page_pdf_with_word();
        viewer.texts.insert(0, viewer.texts[&1].clone());
        let (x, y) = viewer
            .layout
            .to_document(0, Point::new(110., 127.))
            .unwrap();
        let over = iced::Point::new(x, y);
        let force = mouse::Button::Other(winit::platform::force_click::BUTTON);
        for button in [force, mouse::Button::Middle] {
            let mut input = canvas_input(&viewer, Cache::new());
            let _ = crate::lookup_macos::take_recorded();
            input(
                over,
                &[
                    Event::Mouse(mouse::Event::CursorMoved { position: over }),
                    Event::Mouse(mouse::Event::ButtonPressed(button)),
                ],
            );
            let calls = crate::lookup_macos::take_recorded();
            assert_eq!(calls.len(), 1, "{button:?}");
            assert_eq!(calls[0].0, "Aldosterone");
            let (_, msgs) = input(
                over,
                &[
                    Event::Mouse(mouse::Event::ButtonReleased(button)),
                    Event::Window(window::Event::Unfocused),
                    Event::Mouse(mouse::Event::ButtonPressed(button)),
                ],
            );
            assert!(
                crate::lookup_macos::take_recorded().is_empty()
                    && !msgs.iter().any(|m| matches!(m, PdfMessage::Peek { .. }))
            );
        }
    }
}

#[path = "focus_tests.rs"]
mod focus_tests;
