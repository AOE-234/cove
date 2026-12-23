use super::*;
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
    let path = dir.path().join("pages.pdf");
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

struct PageRig {
    renderer: iced::Renderer,
    cache: Cache,
    scroll_id: iced::widget::Id,
    size: Size,
    top_bar: f32,
    sidebar: f32,
    context_menu: bool,
}

impl PageRig {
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
fn a_press_keeps_the_link_it_landed_on() {
    use prev_pdf::engine::{Link, LinkTarget};

    let (_dir, mut viewer) = two_page_pdf_with_word();
    let (x, y) = viewer.layout.to_document(0, Point::new(55., 55.)).unwrap();
    let at = iced::Point::new(x, y);
    let click = [
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ];
    let early = canvas_input(&viewer, Cache::new())(at, &click).1;
    assert!(
        early
            .iter()
            .any(|m| matches!(m, PdfMessage::Press { link: None, .. }))
    );
    // The page's links arrive after the press: it follows none of them.
    let _ = viewer.update(PdfMessage::LinksReady(
        0,
        vec![Link {
            bounds: Rect::new(50., 50., 80., 70.),
            target: LinkTarget::Page {
                index: 1,
                point: None,
            },
        }],
    ));
    for message in early {
        let _ = viewer.update(message);
    }
    assert_eq!(viewer.current, 0);
    // The next click knows the link, and follows it.
    let late = canvas_input(&viewer, Cache::new())(at, &click).1;
    assert!(late.iter().any(|m| matches!(
        m,
        PdfMessage::Press {
            link: Some(LinkTarget::Page { index: 1, .. }),
            ..
        }
    )));
    for message in late {
        let _ = viewer.update(message);
    }
    assert_eq!(viewer.current, 1);
}

#[test]
fn a_middle_click_only_shows_or_closes_a_links_preview() {
    let (_dir, mut viewer) = two_page_pdf_with_word();
    let (sidebar, top_bar, scroll_y) = (143.0_f32, 61.0_f32, 950.0_f32);
    let on_page = |viewer: &PdfViewer, x: f32, y: f32| {
        let (x, y) = viewer.layout.to_document(1, Point::new(x, y)).unwrap();
        (x, y, iced::Point::new(sidebar + x, top_bar + y - scroll_y))
    };
    let (word_x, word_y, word) = on_page(&viewer, 110.0, 127.0);
    let (link_x, link_y, link) = on_page(&viewer, 140.0, 260.0);
    let pdf = |messages: Vec<TestMsg>| -> Vec<PdfMessage> {
        messages
            .into_iter()
            .map(|message| match message {
                TestMsg::Pdf(message) => message,
                TestMsg::Context(..) => panic!("a middle click opened the menu"),
            })
            .collect()
    };
    // Nothing a middle click must never do: select, pan or follow.
    let quiet = |messages: &[PdfMessage]| {
        !messages.iter().any(|m| {
            matches!(
                m,
                PdfMessage::Command(_)
                    | PdfMessage::Panning(_)
                    | PdfMessage::Press { .. }
                    | PdfMessage::Pan { .. }
                    | PdfMessage::OpenPeek
            )
        })
    };
    let mut canvas = PageRig::new(&viewer, sidebar, top_bar, scroll_y, true);

    // On a word, and beside the page: kept from the scrollable, no more.
    for at in [word, iced::Point::new(sidebar + 20.0, top_bar + 40.0)] {
        let (messages, statuses) = canvas.click(&viewer, at, mouse::Button::Middle);
        let messages = pdf(messages);
        assert_eq!(statuses[1], iced::event::Status::Captured);
        assert!(quiet(&messages));
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, PdfMessage::Peek { .. }))
        );
    }
    // The other buttons keep their meaning there.
    assert!(
        pdf(canvas.click(&viewer, word, mouse::Button::Left).0)
            .iter()
            .any(|m| matches!(m, PdfMessage::Press { .. }))
    );
    let right = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
    assert!(
        canvas
            .input(&viewer, word, &[right])
            .0
            .iter()
            .any(|m| matches!(m, TestMsg::Context(x, y)
                if (x - word_x).abs() < 1.0 && (y - word_y).abs() < 1.0))
    );
    let held = |keys| Event::Keyboard(keyboard::Event::ModifiersChanged(keys));
    let (messages, _) = canvas.input(
        &viewer,
        word,
        &[
            held(Modifiers::COMMAND),
            Event::Mouse(mouse::Event::CursorMoved { position: word }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            held(Modifiers::empty()),
        ],
    );
    assert!(
        pdf(messages)
            .iter()
            .any(|m| matches!(m, PdfMessage::Panning(true)))
    );

    // On a link, its preview.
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
    let messages = pdf(canvas.click(&viewer, link, mouse::Button::Middle).0);
    assert!(quiet(&messages));
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, PdfMessage::Peek { x, y }
        if (x - link_x).abs() < 1.0 && (y - link_y).abs() < 1.0))
    );
    for message in messages {
        let _ = viewer.update(message);
    }
    let peek = viewer.peek.as_mut().unwrap();
    assert_eq!(peek.page, 0);
    peek.size = (612.0, 180.0);
    peek.image = Some(iced::widget::image::Handle::from_rgba(1, 1, vec![255; 4]));
    let shown = peek_rect(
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
    let inside = iced::Point::new(shown.center_x(), shown.center_y() - scroll_y);
    // A view too narrow for it still gets one.
    let narrow = Rectangle::new(iced::Point::ORIGIN, Size::new(60.0, 400.0));
    assert!(peek_rect(&viewer, narrow, &narrow).is_some());

    // Inside the preview it does nothing; outside it closes the preview.
    let (messages, statuses) = canvas.click(&viewer, inside, mouse::Button::Middle);
    let messages = pdf(messages);
    assert_eq!(statuses[1], iced::event::Status::Captured);
    assert!(quiet(&messages));
    assert!(!messages.iter().any(|m| matches!(m, PdfMessage::Unpeek)));
    let messages = pdf(canvas.click(&viewer, word, mouse::Button::Middle).0);
    assert!(quiet(&messages));
    assert!(messages.iter().any(|m| matches!(m, PdfMessage::Unpeek)));
    // A left click inside goes there.
    assert!(
        pdf(canvas.click(&viewer, inside, mouse::Button::Left).0)
            .iter()
            .any(|m| matches!(m, PdfMessage::OpenPeek))
    );
}

#[test]
fn eraser_redraw_coalescing_and_zoom_right_after_a_scroll() {
    // 1. Eraser moves request redraws, and Ctrl held right after a scroll zooms at once.
    let (_dir, mut viewer) = two_page_pdf_with_word();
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
    let zooms = msgs
        .iter()
        .filter(|m| matches!(m, PdfMessage::Zoom(Zoom::By { .. })));
    assert_eq!(zooms.count(), 1);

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
}

#[test]
fn focus_loss_releases_command_hand() {
    let (_dir, viewer) = two_page_pdf_with_word();
    let mut input = canvas_input(&viewer, Cache::new());
    let at = iced::Point::new(140., 140.);
    let interaction = |state| match state {
        UiState::Updated {
            mouse_interaction, ..
        } => mouse_interaction,
        _ => panic!("no cursor"),
    };
    let normal = interaction(input(at, &[]).0);
    let held = Event::Keyboard(keyboard::Event::ModifiersChanged(
        keyboard::Modifiers::COMMAND,
    ));
    assert_eq!(interaction(input(at, &[held]).0), mouse::Interaction::Grab);
    let (returned, _) = input(
        at,
        &[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Window(window::Event::Unfocused),
            Event::Window(window::Event::Focused),
        ],
    );
    assert_eq!(interaction(returned), normal);
}
