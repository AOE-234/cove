//! What a PDF window does with its place when its size changes, settled:
//! the window's view under the title bar strip, laid out headless across sizes.

use super::tests::test_output;
use super::*;
use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::{Event, Rectangle, Size, Vector, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev_pdf::engine::Bitmap;
use prev_pdf::geometry::{Point, Rect, Size as PageSize};

const TITLE_BAR: f32 = 28.0;
const WINDOW: Size = Size::new(900.0, 700.0);
const ADD_LABELS: [&str; 2] = ["Add to This PDF", "Add to PDF"];
const OPEN_LABELS: [&str; 2] = ["Open in New Tab", "New Tab"];

struct ScrollerQuery {
    id: Id,
    bounds: Option<Rectangle>,
    offset: Option<Vector>,
}

impl Operation for ScrollerQuery {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        if id == Some(&self.id) {
            self.bounds = Some(bounds);
            self.offset = Some(translation);
        }
    }
}

struct Labels(Vec<(String, Rectangle)>);
impl Operation for Labels {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
        self.0.push((text.into(), bounds));
    }
}

fn run(
    ui: &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>,
    renderer: &iced::Renderer,
    operation: Box<dyn Operation>,
) {
    let mut next = Some(operation);
    while let Some(mut op) = next.take() {
        ui.operate(renderer, op.as_mut());
        if let Outcome::Chain(chained) = op.finish() {
            next = Some(chained);
        }
    }
}

fn redraw() -> Event {
    Event::Window(iced::window::Event::RedrawRequested(
        std::time::Instant::now(),
    ))
}

fn load_card_fonts() {
    let mut system = iced::advanced::graphics::text::font_system()
        .write()
        .unwrap();
    for file in ui::font::files().chain(ui::reading::fonts()) {
        system.load_font(file);
    }
}

struct Harness {
    _dir: tempfile::TempDir,
    pdf: PdfWindow,
    renderer: iced::Renderer,
    cache: Option<Cache>,
    size: Size,
    title_bar: f32,
    pending: Vec<Box<dyn Operation>>,
}

impl Harness {
    fn new(size: Size) -> Self {
        let pixel = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let mut doc = prev_pdf::PictureDocument::new();
        for _ in 0..5 {
            doc.add(
                &pixel,
                PageSize::new(600.0, 800.0),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
        }
        Self::with_document(size, doc.finish().unwrap())
    }

    fn with_document(size: Size, bytes: Vec<u8>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.pdf");
        std::fs::write(&path, bytes).unwrap();
        let (mut pdf, open) = PdfWindow::open(path);
        let _ = pdf.update(test_output(open));
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut harness = Self {
            _dir: dir,
            pdf,
            renderer,
            cache: None,
            size,
            title_bar: TITLE_BAR,
            pending: Vec::new(),
        };
        harness.settle(vec![]);
        harness
    }

    fn pass_with_cursor(&mut self, events: &[Event], cursor: mouse::Cursor) -> Vec<Message> {
        let Self {
            pdf,
            renderer,
            cache,
            size,
            title_bar,
            pending,
            ..
        } = self;
        let root = ui::title_strip(*title_bar, Message::DismissNotice, Some(0), pdf.view());
        let mut ui = UserInterface::build(root, *size, cache.take().unwrap_or_default(), renderer);
        for op in pending.drain(..) {
            run(&mut ui, renderer, op);
        }
        let mut messages = Vec::new();
        let _ = ui.update(
            events,
            cursor,
            renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        *cache = Some(ui.into_cache());
        messages
    }

    fn pass(&mut self, events: &[Event]) -> Vec<Message> {
        self.pass_with_cursor(events, mouse::Cursor::Unavailable)
    }

    fn deliver(&mut self, messages: Vec<Message>) {
        use iced::futures::{StreamExt, executor::block_on};
        for message in messages {
            let Some(stream) = iced_runtime::task::into_stream(self.pdf.update(message)) else {
                continue;
            };
            for action in block_on(stream.collect::<Vec<_>>()) {
                if let iced_runtime::Action::Widget(op) = action {
                    self.pending.push(op);
                }
            }
        }
    }

    fn settle(&mut self, mut events: Vec<Event>) {
        events.push(redraw());
        for _ in 0..10 {
            let msgs = self.pass(&events);
            if msgs.is_empty() && self.pending.is_empty() {
                return;
            }
            self.deliver(msgs);
            events = vec![redraw()];
        }
        panic!("the window kept changing");
    }

    fn resize(&mut self, size: Size) {
        self.size = size;
        self.settle(vec![Event::Window(iced::window::Event::Resized(size))]);
    }

    fn drag(&mut self, size: Size, steps: u16, settled: bool) {
        let from = self.size;
        let mut late = Vec::new();
        for step in 1..=steps {
            let t = f32::from(step) / f32::from(steps);
            let at = Size::new(
                from.width + (size.width - from.width) * t,
                from.height + (size.height - from.height) * t,
            );
            if settled {
                self.resize(at);
            } else {
                self.size = at;
                let msgs = self.pass(&[Event::Window(iced::window::Event::Resized(at))]);
                self.deliver(msgs);
                late.append(&mut self.pending);
            }
        }
        self.pending = late;
        self.settle(vec![]);
    }

    fn viewer(&self) -> &PdfViewer {
        self.pdf.viewer().expect("an open PDF")
    }

    fn query_scroller(&mut self, id: Id) -> (Rectangle, Vector) {
        let Self {
            pdf,
            renderer,
            cache,
            size,
            title_bar,
            ..
        } = self;
        let root = ui::title_strip(*title_bar, Message::DismissNotice, Some(0), pdf.view());
        let mut ui = UserInterface::build(root, *size, cache.take().unwrap_or_default(), renderer);
        let mut q = ScrollerQuery {
            id,
            bounds: None,
            offset: None,
        };
        ui.operate(renderer, &mut q);
        *cache = Some(ui.into_cache());
        (
            q.bounds.expect("scroller bounds"),
            q.offset.expect("scroller offset"),
        )
    }

    fn offset(&mut self) -> Vector {
        let id = self.pdf.canvas_id.clone();
        self.query_scroller(id).1
    }

    fn place(&mut self) -> (usize, Point) {
        let offset = self.offset();
        self.viewer()
            .layout
            .hit_nearest(offset.x, offset.y)
            .expect("a page")
    }

    fn zoom(&mut self, zoom: Zoom) {
        self.deliver(vec![Message::Viewer(PdfMessage::Zoom(zoom))]);
        self.settle(vec![]);
    }

    fn drawn(&mut self) -> Vec<(String, Rectangle)> {
        let Self {
            pdf,
            renderer,
            cache,
            size,
            title_bar,
            ..
        } = self;
        let root = ui::title_strip(*title_bar, Message::DismissNotice, Some(0), pdf.view());
        let mut ui = UserInterface::build(root, *size, cache.take().unwrap_or_default(), renderer);
        let mut labels = Labels(Vec::new());
        ui.operate(renderer, &mut labels);
        ui.draw(
            renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style {
                text_color: iced::Color::BLACK,
            },
            mouse::Cursor::Unavailable,
        );
        *cache = Some(ui.into_cache());
        labels.0
    }
}

#[track_caller]
fn assert_kept(before: (usize, Point), after: (usize, Point), slack: f32, what: &str) {
    assert_eq!(after.0, before.0, "{what}: {before:?} -> {after:?}");
    assert!(
        (after.1.x - before.1.x).abs() <= slack && (after.1.y - before.1.y).abs() <= slack,
        "{what}: {before:?} -> {after:?}"
    );
}

fn scrolled(size: Size) -> (Harness, (usize, Point)) {
    let mut h = Harness::new(size);
    let page = h.viewer().layout.page_area(2).unwrap();
    let dy = page.y + page.height * 0.4 - h.viewer().view.y;
    h.deliver(vec![Message::Viewer(PdfMessage::ScrollBy { dx: 0.0, dy })]);
    h.settle(vec![]);
    let place = h.place();
    assert!(
        place.0 == 2 && place.1.y > 200.0 && place.1.y < 600.0,
        "{place:?}"
    );
    (h, place)
}

fn scrolled_in(mode: ViewMode) -> (Harness, (usize, Point)) {
    let mut h = Harness::new(WINDOW);
    h.deliver(vec![Message::ModeSelected(ModeChoice(mode))]);
    h.settle(vec![]);
    h.zoom(Zoom::To(2.0));
    h.deliver(vec![Message::Viewer(PdfMessage::GoTo {
        page: 2,
        point: Some(Point::new(60.0, 300.0)),
    })]);
    h.settle(vec![]);
    let place = h.place();
    assert_eq!(place.0, 2, "{mode:?}: {place:?}");
    (h, place)
}

#[test]
fn settled_and_drag_resizes_keep_reading_place() {
    // 1. Settled resizes keep reading place in Continuous/TwoPages and page top in SinglePage.
    for mode in [
        ViewMode::Continuous,
        ViewMode::TwoPages,
        ViewMode::SinglePage,
    ] {
        let (mut h, place) = scrolled_in(mode);
        for size in [
            Size::new(1300.0, 900.0),
            Size::new(700.0, 500.0),
            WINDOW,
            Size::new(1512.0, 954.0),
            WINDOW,
        ] {
            h.resize(size);
            let shown = h.place();
            assert_eq!(shown.0, place.0, "{mode:?} at {size:?}");
            if mode == ViewMode::SinglePage {
                assert!(shown.1.y <= 1.0, "{mode:?} at {size:?}: {shown:?}");
            } else {
                assert!(
                    (shown.1.y - place.1.y).abs() <= 1.0,
                    "{mode:?} at {size:?}: {shown:?}"
                );
            }
        }
    }

    // 2. Settled drag resizes (fit-width and zoomed) and fast unsettled drag keep reading place.
    let (mut h, place) = scrolled(WINDOW);
    for (size, steps) in [
        (Size::new(1300.0, 900.0), 12),
        (Size::new(700.0, 500.0), 12),
        (WINDOW, 6),
    ] {
        h.drag(size, steps, true);
        assert_kept(place, h.place(), 5.0, &format!("dragged to {size:?}"));
    }
    let (mut h, place) = scrolled_in(ViewMode::Continuous);
    for (size, what) in [
        (Size::new(1200.0, 850.0), "zoomed larger"),
        (Size::new(700.0, 550.0), "zoomed smaller"),
    ] {
        h.drag(size, 8, true);
        assert_kept(place, h.place(), 1.0, what);
    }
    let (mut h, place) = scrolled(WINDOW);
    h.drag(Size::new(1300.0, 900.0), 12, false);
    assert_kept(place, h.place(), 1.0, "fast drag");
}

#[test]
fn clicking_a_partly_visible_thumbnail_does_not_reorder_pages() {
    use iced::futures::{StreamExt, executor::block_on};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("distinct-pages.pdf");
    let pixel = Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let heights = [600.0, 650.0, 700.0, 750.0, 800.0];
    let mut doc = prev_pdf::PictureDocument::new();
    for height in heights {
        doc.add(
            &pixel,
            PageSize::new(600.0, height),
            Rect::new(0.0, 0.0, 1.0, 1.0),
        )
        .unwrap();
    }
    let original = doc.finish().unwrap();
    std::fs::write(&path, &original).unwrap();

    let mut h = Harness::new(Size::new(900.0, 660.0));
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(test_output(open));
    h.pdf = pdf;
    h.cache = None;
    h.deliver(vec![Message::ShowSidebar(Some(Sidebar::Thumbnails))]);
    h.settle(vec![]);
    let thumbs_id = h.pdf.thumbnails_id.clone();
    let (bounds, _) = h.query_scroller(thumbs_id);
    let cursor = iced::Point::new(
        bounds.x + bounds.width / 2.0,
        bounds.y + bounds.height - 7.0,
    );
    let send = |h: &mut Harness, ev: Event| {
        let msgs = h.pass_with_cursor(&[ev], mouse::Cursor::Available(cursor));
        h.deliver(msgs);
    };
    send(
        &mut h,
        Event::Mouse(mouse::Event::CursorMoved { position: cursor }),
    );
    send(
        &mut h,
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    );
    assert!(h.pdf.wants_release() && h.viewer().current == 2);
    for _ in 0..2 {
        send(&mut h, redraw());
    }
    assert!(
        h.pdf.dragging_gap().is_none(),
        "stationary auto-scroll must not arm reorder"
    );
    send(
        &mut h,
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    );
    if h.pdf.wants_release() {
        h.deliver(vec![Message::ThumbnailsReleased]);
    }
    let _ = block_on(
        iced_runtime::task::into_stream(h.pdf.save_everything())
            .unwrap()
            .collect::<Vec<_>>(),
    );
    assert_eq!(
        h.viewer()
            .info
            .page_sizes
            .iter()
            .map(|s| s.height)
            .collect::<Vec<_>>(),
        heights
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn zoomed_out_and_fit_width_pages_keep_equal_margins_to_sidebar_and_scroll_track() {
    const TRACK: f32 = 8.0;
    let mut h = Harness::new(WINDOW);
    for fit_width in [false, true] {
        for (screen, title_bar, height) in
            [("windowed", TITLE_BAR, 800.0), ("full screen", 0.0, 982.0)]
        {
            for width in [860.0, 1100.0, 1512.0] {
                h.title_bar = title_bar;
                h.resize(Size::new(width, height));
                h.settle(vec![]);
                for mode in [ViewMode::Continuous, ViewMode::TwoPages] {
                    h.deliver(vec![Message::Viewer(PdfMessage::SetMode(mode))]);
                    h.settle(vec![]);
                    if !fit_width {
                        h.zoom(Zoom::To(0.25));
                    }
                    for sidebar in [None, Some(Sidebar::Thumbnails), None] {
                        h.deliver(vec![Message::ShowSidebar(sidebar)]);
                        h.settle(vec![]);
                        if fit_width {
                            h.zoom(Zoom::FitWidth);
                        }
                        let offset = h.offset();
                        let v = h.viewer();
                        let first = v.layout.page_area(0).unwrap();
                        let last = if mode == ViewMode::TwoPages {
                            v.layout.page_area(1).unwrap()
                        } else {
                            first
                        };
                        let (left, right) = (
                            first.x - offset.x,
                            v.view.width - TRACK - (last.right() - offset.x),
                        );
                        let case = format!(
                            "fit={fit_width} {screen} {width} {mode:?} sb={}",
                            sidebar.is_some()
                        );
                        assert!((left - right).abs() <= 0.5, "{case}: {left} vs {right}");
                        if fit_width {
                            assert!(
                                (left - ((v.view.width - TRACK) * 0.025 + 0.25)).abs() < 0.01
                                    && (right - left).abs() < 0.01
                                    && v.layout.content.width <= v.view.width + 0.01,
                                "{case}"
                            );
                        } else {
                            assert!(
                                (v.view.width < width) == sidebar.is_some() && left > 50.0,
                                "{case}"
                            );
                        }
                    }
                }
            }
        }
    }
}

fn assert_card_inside(case: &str, canvas: Rectangle, card: Rectangle) {
    assert!(
        card.width > 1.0
            && card.x >= canvas.x
            && card.x + card.width <= canvas.x + canvas.width
            && card.y >= canvas.y
            && card.y + card.height <= canvas.y + canvas.height,
        "{case}: {card:?} outside {canvas:?}"
    );
}

fn check_single_card(
    cards: drag_ui::WindowCards,
    mut check: impl FnMut(&mut Harness, Rectangle, Vec<(String, Rectangle)>, &str),
) {
    load_card_fonts();
    let mut checked = 0;
    let mut h = Harness::new(WINDOW);
    for width in [420.0, 560.0, 756.0, 1100.0, 1512.0] {
        for height in [320.0, 560.0, 982.0] {
            for sidebar in [false, true] {
                h.resize(Size::new(width, height));
                h.deliver(vec![Message::ShowSidebar(
                    sidebar.then_some(Sidebar::Thumbnails),
                )]);
                h.settle(vec![]);
                h.drawn();
                let canvas = h.pdf.canvas_bounds.get();
                let case = format!("{width} × {height}, sidebar {sidebar}");
                let _ = h.pdf.window_drag_over(
                    Some((canvas.center_x(), canvas.center_y())),
                    cards,
                    false,
                    0.0,
                );
                h.drawn();
                let labels = h.drawn();
                check(&mut h, canvas, labels, &case);
                assert!(!h.pdf.has_canvas_drop_overlay(), "{case}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 30);
}

#[test]
fn drop_cards_layout_targeting_and_single_card_overlays_fit_every_window_size() {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self, Paragraph as _};
    load_card_fonts();

    // 1. Add card on left, Open on right; hover, gap, off-card, and Ctrl targeting.
    for width in [760.0, 1100.0, 1512.0] {
        let mut h = Harness::new(Size::new(width, 800.0));
        h.drawn();
        let canvas = h.pdf.canvas_bounds.get();
        assert!(canvas.width > 100.0);
        h.pdf
            .set_canvas_drop_preview(Some((canvas.center_x(), canvas.center_y())), 1);
        let labels = h.drawn();
        let find = |n: &str| labels.iter().rev().find(|(t, _)| t == n).unwrap().1;
        let (add, open) = (find("Add to This PDF"), find("Open in New Tab"));
        assert!(add.x + add.width < open.x);
        let (left, right) = drag_ui::drop_card_bounds(canvas);
        assert!(left.contains(add.center()) && right.contains(open.center()));
        for (mods, at, card, target) in [
            (
                Modifiers::default(),
                (add.center_x(), add.center_y()),
                Some(drag_ui::CanvasDropCard::AddToThisPdf),
                DropTarget::AddToThisPdf,
            ),
            (
                Modifiers::default(),
                (open.center_x(), open.center_y()),
                Some(drag_ui::CanvasDropCard::OpenInNewTab),
                DropTarget::OpenInNewTab,
            ),
            (
                Modifiers::default(),
                (left.x - 10.0, left.center_y()),
                None,
                DropTarget::Cancel,
            ),
            (
                Modifiers::default(),
                (right.x - 4.0, right.center_y()),
                None,
                DropTarget::Cancel,
            ),
            (
                Modifiers::CTRL,
                (open.center_x(), open.center_y()),
                Some(drag_ui::CanvasDropCard::AddToThisPdf),
                DropTarget::AddToThisPdf,
            ),
        ] {
            h.pdf.modifiers = mods;
            h.pdf.set_canvas_drop_preview(Some(at), 1);
            h.drawn();
            h.pdf.set_canvas_drop_preview(Some(at), 1);
            assert_eq!(h.pdf.canvas_drop_hover.and_then(|hv| hv.card), card);
            assert_eq!(h.pdf.take_drop_target(at.0, at.1, false), target);
        }
        h.pdf.modifiers = Modifiers::default();
    }

    // 2. 80 window sizes × sidebar states keep every line single-line inside cards and pill.
    let natural = |line: &str, size: f32, font: iced::Font| {
        Paragraph::with_text(text::Text {
            content: line,
            bounds: Size::INFINITE,
            size: iced::Pixels(size),
            line_height: Default::default(),
            font,
            align_x: Default::default(),
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        })
        .min_width()
    };
    let mut checked = 0;
    let mut h = Harness::new(WINDOW);
    for width in [420.0, 480.0, 560.0, 640.0, 756.0, 900.0, 1100.0, 1512.0] {
        for height in [320.0, 400.0, 560.0, 800.0, 982.0] {
            for sidebar in [false, true] {
                h.resize(Size::new(width, height));
                h.deliver(vec![Message::ShowSidebar(
                    sidebar.then_some(Sidebar::Thumbnails),
                )]);
                h.settle(vec![]);
                h.drawn();
                let canvas = h.pdf.canvas_bounds.get();
                let case = format!("{width} × {height}, sb={sidebar}");
                h.pdf
                    .set_canvas_drop_preview(Some((canvas.center_x(), canvas.center_y())), 1);
                h.drawn();
                let labels = h.drawn();
                let (add_card, open_card) = drag_ui::drop_card_bounds(canvas);
                let cards = [add_card, open_card];
                let lowest = (add_card.y + add_card.height).max(open_card.y + open_card.height);
                for c in cards {
                    assert!(
                        c.x >= canvas.x
                            && c.x + c.width <= canvas.x + canvas.width
                            && c.y >= canvas.y,
                        "{case}"
                    );
                }
                let pick = |names: [&str; 2]| {
                    labels
                        .iter()
                        .find(|(t, _)| names.contains(&t.as_str()))
                        .unwrap()
                        .1
                };
                let (add, open) = (pick(ADD_LABELS), pick(OPEN_LABELS));
                assert!(
                    add_card.contains(add.center()) && open_card.contains(open.center()),
                    "{case}"
                );
                let (mut lines, mut hint) = (0, None);
                for (text, b) in &labels {
                    let card = cards.iter().find(|c| c.contains(b.center()));
                    let below = b.y > lowest && b.y < lowest + 84.0 && canvas.contains(b.center());
                    if card.is_none() && !below {
                        continue;
                    }
                    lines += 1;
                    assert!(b.height < 25.0, "{case}: {text}");
                    let font = if ADD_LABELS.contains(&text.as_str())
                        || OPEN_LABELS.contains(&text.as_str())
                    {
                        crate::ui::reading::name_font()
                    } else {
                        ui::font::TEXT
                    };
                    assert!(
                        natural(text, b.height / 1.3, font) <= b.width + 0.5,
                        "{case}: {text}"
                    );
                    if let Some(c) = card {
                        assert!(
                            b.x >= c.x + 8.0
                                && b.x + b.width <= c.x + c.width - 8.0
                                && b.y >= c.y + 2.0
                                && b.y + b.height <= c.y + c.height - 2.0,
                            "{case}: {text}"
                        );
                    } else {
                        hint = Some(*b);
                    }
                }
                let hint = hint.expect("hint");
                let pill_top = hint.center_y() - 15.0;
                assert!(
                    lines == 5
                        && hint.x >= canvas.x + 8.0
                        && hint.x + hint.width <= canvas.x + canvas.width - 8.0,
                    "{case}"
                );
                assert!(
                    pill_top >= lowest + 13.5 && pill_top + 30.0 <= canvas.y + canvas.height,
                    "{case}"
                );
                for (at, card, target) in [
                    (
                        add,
                        drag_ui::CanvasDropCard::AddToThisPdf,
                        DropTarget::AddToThisPdf,
                    ),
                    (
                        open,
                        drag_ui::CanvasDropCard::OpenInNewTab,
                        DropTarget::OpenInNewTab,
                    ),
                ] {
                    let pt = (at.center_x(), at.center_y());
                    h.pdf.set_canvas_drop_preview(Some(pt), 1);
                    h.drawn();
                    h.pdf.set_canvas_drop_preview(Some(pt), 1);
                    assert!(
                        h.pdf.canvas_drop_hover.and_then(|hv| hv.card) == Some(card)
                            && h.pdf.take_drop_target(pt.0, pt.1, false) == target,
                        "{case}"
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 80);

    // 3. Multi-tab window over PDF shows only Open in New Tabs and matches aimed bounds.
    let multi = drag_ui::WindowCards::opens(3);
    check_single_card(multi, |h, canvas, labels, case| {
        assert!(
            !labels.iter().any(|(t, _)| ADD_LABELS.contains(&t.as_str())),
            "{case}"
        );
        assert!(
            labels
                .iter()
                .any(|(t, _)| ["Open in New Tabs", "New Tabs"].contains(&t.as_str())),
            "{case}"
        );
        let card = h.pdf.open_drop_card_bounds.get();
        assert_card_inside(case, canvas, card);
        let aimed =
            drag_ui::join_card_bounds(canvas.size()) + iced::Vector::new(canvas.x, canvas.y);
        assert!(
            (aimed.x - card.x).abs() < 1.0
                && (aimed.y - card.y).abs() < 1.0
                && (aimed.width - card.width).abs() < 1.0
                && (aimed.height - card.height).abs() < 1.0,
            "{case}"
        );
        for (text, b) in labels.iter().filter(|(_, b)| card.contains(b.center())) {
            assert!(
                b.height < 25.0
                    && b.x >= card.x + 8.0
                    && b.x + b.width <= card.x + card.width - 8.0,
                "{case}: {text}"
            );
        }
        let at = (card.center_x(), card.center_y());
        assert_eq!(
            h.pdf.window_drop_spot(at.0, at.1),
            Some(DropTarget::OpenInNewTab),
            "{case}"
        );
        let add = drag_ui::drop_card_bounds(canvas).0;
        if !card.contains(add.center()) {
            assert_eq!(
                h.pdf.window_drop_spot(add.center_x(), add.center_y()),
                None,
                "{case}"
            );
        }
        let _ = h.pdf.window_drag_over(Some(at), multi, true, 1.0);
        assert_eq!(
            h.pdf.window_drop_target(at.0, at.1),
            Some(DropTarget::OpenInNewTab),
            "{case}"
        );
    });

    // 4. Photo window resting over PDF shows only Add to This PDF and waits for pointer movement.
    check_single_card(drag_ui::WindowCards::ADD_ONLY, |h, canvas, labels, case| {
        assert!(
            !labels
                .iter()
                .any(|(t, _)| OPEN_LABELS.contains(&t.as_str())),
            "{case}"
        );
        let add = labels
            .iter()
            .find(|(t, _)| ADD_LABELS.contains(&t.as_str()))
            .unwrap()
            .1;
        let card = h.pdf.add_drop_card_bounds.get();
        assert_card_inside(case, canvas, card);
        for (text, b) in labels.iter().filter(|(_, b)| card.contains(b.center())) {
            assert!(
                b.height < 25.0
                    && b.x >= card.x + 8.0
                    && b.x + b.width <= card.x + card.width - 8.0
                    && b.y >= card.y + 2.0
                    && b.y + b.height <= card.y + card.height - 2.0,
                "{case}: {text}"
            );
        }
        let at = (add.center_x(), add.center_y());
        let _ = h
            .pdf
            .window_drag_over(Some(at), drag_ui::WindowCards::ADD_ONLY, false, 0.0);
        assert_eq!(h.pdf.window_drop_target(at.0, at.1), None, "{case}");
        let move_over = |h: &mut Harness, pt: (f32, f32)| {
            let _ = h
                .pdf
                .window_drag_over(Some(pt), drag_ui::WindowCards::ADD_ONLY, true, 0.0);
            h.drawn();
            let _ = h
                .pdf
                .window_drag_over(Some(pt), drag_ui::WindowCards::ADD_ONLY, true, 0.0);
        };
        move_over(h, at);
        assert!(
            h.pdf.canvas_drop_hover.and_then(|hv| hv.card)
                == Some(drag_ui::CanvasDropCard::AddToThisPdf)
                && h.pdf.window_drop_target(at.0, at.1) == Some(DropTarget::AddToThisPdf),
            "{case}"
        );
        let open = drag_ui::drop_card_bounds(canvas).1;
        let away = (open.x + open.width - 4.0, open.y + open.height - 4.0);
        if !card.contains(iced::Point::new(away.0, away.1)) {
            move_over(h, away);
            assert_eq!(h.pdf.window_drop_target(away.0, away.1), None, "{case}");
        }
    });
}

mod jumps;
mod repeated_field;
