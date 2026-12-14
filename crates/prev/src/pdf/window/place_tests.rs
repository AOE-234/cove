//! What a PDF window does with its place when its size changes, settled:
//! the window's view under the title bar strip the app puts over it, laid
//! out headless at one size and then another with the same widget state,
//! as iced keeps it. The viewer's scrolling is 2fb9840's; these tests say
//! what it does, and the app's own tests (`app/place_tests.rs`) that full
//! screen is an ordinary resize to it.

use super::tests::test_output;
use super::*;
use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::{Event, Rectangle, Size, Vector, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev_pdf::engine::Bitmap;
use prev_pdf::geometry::{Point, Rect, Size as PageSize};

/// The strip the app leaves for the macOS title bar: there in a window,
/// gone in full screen.
const TITLE_BAR: f32 = 28.0;

/// Reads the offset of the page canvas's scrollable, as laid out.
struct Offset {
    id: Id,
    found: Option<Vector>,
}

impl Operation for Offset {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.id) {
            self.found = Some(translation);
        }
    }
}

/// Runs `operation` over the interface as the runtime does, following
/// any operation it chains to.
fn run(
    ui: &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>,
    renderer: &iced::Renderer,
    operation: Box<dyn Operation>,
) {
    let mut next = Some(operation);
    while let Some(mut operation) = next.take() {
        ui.operate(renderer, operation.as_mut());
        if let Outcome::Chain(chained) = operation.finish() {
            next = Some(chained);
        }
    }
}

/// A PDF window in a headless interface whose widget state is kept from
/// frame to frame, as iced keeps it.
struct Harness {
    _dir: tempfile::TempDir,
    pdf: PdfWindow,
    renderer: iced::Renderer,
    cache: Option<Cache>,
    size: Size,
    title_bar: f32,
    /// Widget operations asked for and not yet run, such as scrolling.
    pending: Vec<Box<dyn Operation>>,
}

impl Harness {
    fn new(size: Size) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("five pages.pdf");
        let pixel = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let mut document = prev_pdf::PictureDocument::new();
        for _ in 0..5 {
            document
                .add(
                    &pixel,
                    PageSize::new(600.0, 800.0),
                    Rect::new(0.0, 0.0, 1.0, 1.0),
                )
                .unwrap();
        }
        std::fs::write(&path, document.finish().unwrap()).unwrap();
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

    /// One pass of the runtime: the view built at the window's size with
    /// the kept state, the operations waiting run on it, then `events`.
    fn pass(&mut self, events: &[Event]) -> Vec<Message> {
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
        for operation in pending.drain(..) {
            run(&mut ui, renderer, operation);
        }
        let mut messages = Vec::new();
        let _ = ui.update(
            events,
            mouse::Cursor::Unavailable,
            renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        *cache = Some(ui.into_cache());
        messages
    }

    /// Hands `messages` to the window and keeps the widget operations the
    /// resulting tasks ask for; other results, such as rendered tiles,
    /// are not needed here.
    fn deliver(&mut self, messages: Vec<Message>) {
        use iced::futures::{StreamExt, executor::block_on};
        for message in messages {
            let task = self.pdf.update(message);
            let Some(stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            for action in block_on(stream.collect::<Vec<_>>()) {
                if let iced_runtime::Action::Widget(operation) = action {
                    self.pending.push(operation);
                }
            }
        }
    }

    /// Delivers `events`, then redraws, handing on what each pass gives,
    /// until nothing more happens.
    fn settle(&mut self, mut events: Vec<Event>) {
        events.push(redraw());
        for _ in 0..10 {
            let messages = self.pass(&events);
            if messages.is_empty() && self.pending.is_empty() {
                return;
            }
            self.deliver(messages);
            events = vec![redraw()];
        }
        panic!("the window kept changing");
    }

    /// The window changes to `size`, as winit reports it.
    fn resize(&mut self, size: Size) {
        self.size = size;
        self.settle(vec![Event::Window(iced::window::Event::Resized(size))]);
    }

    /// The window dragged to `size` through `steps` sizes on the way. With
    /// `settled`, each size settles before the next, the scrolling asked
    /// for at it done; without, the scrolling asked for at every size
    /// arrives only after the drag ends.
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
                continue;
            }
            self.size = at;
            let messages = self.pass(&[Event::Window(iced::window::Event::Resized(at))]);
            self.deliver(messages);
            late.append(&mut self.pending);
        }
        self.pending = late;
        self.settle(vec![]);
    }

    fn viewer(&self) -> &PdfViewer {
        self.pdf.viewer().expect("an open PDF")
    }

    /// The scroll offset the canvas is drawn at.
    fn offset(&mut self) -> Vector {
        let id = self.pdf.canvas_id.clone();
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
        let mut offset = Offset { id, found: None };
        ui.operate(renderer, &mut offset);
        *cache = Some(ui.into_cache());
        offset.found.expect("the page canvas")
    }

    /// The place shown at the view's top-left corner, as drawn: a page and
    /// a point on it in page points.
    fn place(&mut self) -> (usize, Point) {
        let offset = self.offset();
        self.viewer()
            .layout
            .hit_nearest(offset.x, offset.y)
            .expect("a page")
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) {
        let messages = vec![Message::Viewer(PdfMessage::ScrollBy { dx, dy })];
        self.deliver(messages);
        self.settle(vec![]);
    }

    fn zoom(&mut self, zoom: Zoom) {
        self.deliver(vec![Message::Viewer(PdfMessage::Zoom(zoom))]);
        self.settle(vec![]);
    }
}

fn redraw() -> Event {
    Event::Window(iced::window::Event::RedrawRequested(
        std::time::Instant::now(),
    ))
}

/// Same page, and the same point of it within `slack` page points.
#[track_caller]
fn assert_kept(before: (usize, Point), after: (usize, Point), slack: f32, what: &str) {
    assert_eq!(
        after.0, before.0,
        "{what}: page {before:?} became {after:?}"
    );
    assert!(
        (after.1.x - before.1.x).abs() <= slack && (after.1.y - before.1.y).abs() <= slack,
        "{what}: {before:?} became {after:?}"
    );
}

const WINDOW: Size = Size::new(900.0, 700.0);

/// Partway down the third page, not at a page boundary.
fn scrolled(size: Size) -> (Harness, (usize, Point)) {
    let mut harness = Harness::new(size);
    let page = harness.viewer().layout.page_area(2).unwrap();
    let view = harness.viewer().view;
    harness.scroll_by(0.0, page.y + page.height * 0.4 - view.y);
    let place = harness.place();
    assert_eq!(place.0, 2, "{place:?}");
    assert!(place.1.y > 200.0 && place.1.y < 600.0, "{place:?}");
    (harness, place)
}

/// Each view mode, partway down the third page at twice the size.
fn scrolled_in(mode: ViewMode) -> (Harness, (usize, Point)) {
    let mut harness = Harness::new(WINDOW);
    harness.deliver(vec![Message::ModeSelected(ModeChoice(mode))]);
    harness.settle(vec![]);
    harness.zoom(Zoom::To(2.0));
    harness.deliver(vec![Message::Viewer(PdfMessage::GoTo {
        page: 2,
        point: Some(Point::new(60.0, 300.0)),
    })]);
    harness.settle(vec![]);
    let place = harness.place();
    assert_eq!(place.0, 2, "{mode:?}: {place:?}");
    (harness, place)
}

/// In Continuous and Two Pages, a settled resize keeps the line at the
/// top of the view: larger, smaller, back, and maximised in both
/// directions with the title bar unchanged. Sideways the point can move
/// when the window gets wide enough to show more of the page's side. In
/// Single Page, as 2fb9840 does, the page stays and is shown from its top.
#[test]
fn a_settled_resize_keeps_the_place_as_2fb9840_does() {
    for mode in [
        ViewMode::Continuous,
        ViewMode::TwoPages,
        ViewMode::SinglePage,
    ] {
        let (mut harness, place) = scrolled_in(mode);
        for size in [
            Size::new(1300.0, 900.0),
            Size::new(700.0, 500.0),
            WINDOW,
            Size::new(1512.0, 954.0),
            WINDOW,
        ] {
            harness.resize(size);
            let what = format!("{mode:?} at {size:?}");
            if mode == ViewMode::SinglePage {
                let shown = harness.place();
                assert_eq!(shown.0, place.0, "{what}: {shown:?}");
                assert!(shown.1.y <= 1.0, "{what}: {shown:?}");
            } else {
                let shown = harness.place();
                assert_eq!(shown.0, place.0, "{what}: {shown:?}");
                assert!((shown.1.y - place.1.y).abs() <= 1.0, "{what}: {shown:?}");
            }
        }
    }
}

/// A window dragged larger and smaller, each size settled before the
/// next, keeps the place. At the default zoom, which follows the window's
/// width, 2fb9840 creeps down by about a seventh of a point a size (4.15
/// points after these 30 sizes; at a fixed zoom it does not creep).
#[test]
fn a_settled_drag_resize_keeps_the_place() {
    let (mut harness, place) = scrolled(WINDOW);
    for (size, steps) in [
        (Size::new(1300.0, 900.0), 12),
        (Size::new(700.0, 500.0), 12),
        (WINDOW, 6),
    ] {
        harness.drag(size, steps, true);
        assert_kept(place, harness.place(), 5.0, &format!("dragged to {size:?}"));
    }
    let (mut harness, place) = scrolled_in(ViewMode::Continuous);
    harness.drag(Size::new(1200.0, 850.0), 8, true);
    assert_kept(place, harness.place(), 1.0, "zoomed, dragged larger");
    harness.drag(Size::new(700.0, 550.0), 8, true);
    assert_kept(place, harness.place(), 1.0, "zoomed, dragged smaller");
}

#[test]
fn a_drag_faster_than_its_scrolling_keeps_the_place() {
    let (mut harness, place) = scrolled(WINDOW);
    harness.drag(Size::new(1300.0, 900.0), 12, false);
    assert_kept(place, harness.place(), 1.0, "dragged larger");
}

#[test]
fn clicking_a_partly_visible_thumbnail_does_not_reorder_pages() {
    use iced::futures::{StreamExt, executor::block_on};

    // Five pages with distinct heights so a reorder is immediately observable.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("distinct-pages.pdf");
    let pixel = Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut document = prev_pdf::PictureDocument::new();
    let heights = [600.0, 650.0, 700.0, 750.0, 800.0];
    for height in heights {
        document
            .add(
                &pixel,
                PageSize::new(600.0, height),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
    }
    let original = document.finish().unwrap();
    std::fs::write(&path, &original).unwrap();

    let mut harness = Harness::new(Size::new(900.0, 660.0));
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(test_output(open));
    harness.pdf = pdf;
    harness.cache = None;
    harness.deliver(vec![Message::ShowSidebar(Some(Sidebar::Thumbnails))]);
    harness.settle(vec![]);

    struct SidebarBounds(Id, Option<Rectangle>);
    impl Operation for SidebarBounds {
        fn traverse(&mut self, apply: &mut dyn FnMut(&mut dyn Operation)) {
            apply(self);
        }
        fn scrollable(
            &mut self,
            id: Option<&Id>,
            bounds: Rectangle,
            _: Rectangle,
            _: Vector,
            _: &mut dyn Scrollable,
        ) {
            if id == Some(&self.0) {
                self.1 = Some(bounds);
            }
        }
    }
    let mut query = SidebarBounds(harness.pdf.thumbnails_id.clone(), None);
    let root = ui::title_strip(
        harness.title_bar,
        Message::DismissNotice,
        Some(0),
        harness.pdf.view(),
    );
    let mut view = UserInterface::build(
        root,
        harness.size,
        harness.cache.take().unwrap(),
        &mut harness.renderer,
    );
    view.operate(&harness.renderer, &mut query);
    harness.cache = Some(view.into_cache());
    let bounds = query.1.unwrap();
    let cursor = iced::Point::new(
        bounds.x + bounds.width / 2.0,
        bounds.y + bounds.height - 7.0,
    );

    let pass = |h: &mut Harness, event: Event| {
        let root = ui::title_strip(h.title_bar, Message::DismissNotice, Some(0), h.pdf.view());
        let mut view = UserInterface::build(root, h.size, h.cache.take().unwrap(), &mut h.renderer);
        for operation in h.pending.drain(..) {
            run(&mut view, &h.renderer, operation);
        }
        let mut messages = Vec::new();
        let _ = view.update(
            &[event],
            mouse::Cursor::Available(cursor),
            &mut h.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        h.cache = Some(view.into_cache());
        h.deliver(messages);
    };

    pass(
        &mut harness,
        Event::Mouse(mouse::Event::CursorMoved { position: cursor }),
    );
    pass(
        &mut harness,
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    );
    assert!(harness.pdf.wants_release());
    assert_eq!(harness.viewer().current, 2);
    for _ in 0..2 {
        pass(&mut harness, redraw());
    }
    assert!(
        harness.pdf.dragging_gap().is_none(),
        "sidebar auto-scroll under a stationary cursor must not arm a reorder"
    );
    pass(
        &mut harness,
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    );
    if harness.pdf.wants_release() {
        harness.deliver(vec![Message::ThumbnailsReleased]);
    }
    let save = harness.pdf.save_everything();
    let _ = block_on(
        iced_runtime::task::into_stream(save)
            .unwrap()
            .collect::<Vec<_>>(),
    );
    let actual_heights: Vec<f32> = harness
        .viewer()
        .info
        .page_sizes
        .iter()
        .map(|s| s.height)
        .collect();
    assert_eq!(actual_heights, heights);
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

/// Wish 168, the reader on centring a zoomed-out page between the window's left
/// edge and the scroll bar: "we need to do this without the sidebar like
/// preview", and on #157's 17.5 pt Preview strip: "i dont really care about
/// this we can skip". Zoomed out, the gap left of the page (to the window
/// edge, or the sidebar when it is open) equals the gap from the page to
/// the scroll bar's resting track, sidebar closed, open and closed again,
/// windowed and full screen, in Continuous and Two Pages (wish 154 had it
/// only beside the sidebar).
#[test]
fn a_zoomed_out_page_centres_between_the_left_edge_and_the_scroll_bar() {
    /// The scroll bar track's reach in from the right edge (wish 154).
    const TRACK: f32 = 8.0;
    for (screen, title_bar, height) in [("windowed", TITLE_BAR, 800.0), ("full screen", 0.0, 982.0)]
    {
        for width in [860.0, 1100.0, 1512.0] {
            let mut harness = Harness::new(Size::new(width, height));
            harness.title_bar = title_bar;
            harness.settle(vec![]);
            for mode in [ViewMode::Continuous, ViewMode::TwoPages] {
                harness.deliver(vec![Message::Viewer(PdfMessage::SetMode(mode))]);
                harness.settle(vec![]);
                harness.zoom(Zoom::To(0.25));
                for sidebar in [None, Some(Sidebar::Thumbnails), None] {
                    harness.deliver(vec![Message::ShowSidebar(sidebar)]);
                    harness.settle(vec![]);
                    let offset = harness.offset();
                    let viewer = harness.viewer();
                    let first = viewer.layout.page_area(0).unwrap();
                    let last = match mode {
                        ViewMode::TwoPages => viewer.layout.page_area(1).unwrap(),
                        _ => first,
                    };
                    let left = first.x - offset.x;
                    let right = viewer.view.width - TRACK - (last.right() - offset.x);
                    let case = format!(
                        "{screen} {width}, {mode:?}, sidebar {}",
                        if sidebar.is_some() { "open" } else { "closed" }
                    );
                    assert_eq!(
                        viewer.view.width < width,
                        sidebar.is_some(),
                        "{case}: the sidebar takes room only while open"
                    );
                    assert!(left > 50.0, "{case}: zoomed out, the page is narrow");
                    assert!(
                        (left - right).abs() <= 0.5,
                        "{case}: {left} left of the page and {right} from it to the scroll bar"
                    );
                }
            }
        }
    }
}

/// Wish 167, the reader on a Fit Width page with the sidebar closed: "why is that
/// so off the space". The page started 10 pt from the window's left edge
/// and ended 20 pt short of the scroll bar. Fit Width now leaves the same
/// gap on its left (to the sidebar or the window edge) as on its right (to
/// the scroll bar's resting track), sidebar open or closed, windowed or in
/// full screen, in Continuous and Two Pages, with nothing to scroll
/// sideways. Wish 168, the reader: "yes make fit width tight like preview": the
/// gap is only 4 pt, so the page nearly touches both sides.
#[test]
fn fit_width_leaves_equal_gaps_to_the_window_edge_and_the_scroll_bar() {
    /// The scroll bar track's reach in from the right edge (wish 154).
    const TRACK: f32 = 8.0;
    for (screen, title_bar, height) in [("windowed", TITLE_BAR, 800.0), ("full screen", 0.0, 982.0)]
    {
        for width in [860.0, 1100.0, 1512.0] {
            let mut harness = Harness::new(Size::new(width, height));
            harness.title_bar = title_bar;
            harness.settle(vec![]);
            for mode in [ViewMode::Continuous, ViewMode::TwoPages] {
                harness.deliver(vec![Message::Viewer(PdfMessage::SetMode(mode))]);
                harness.settle(vec![]);
                for sidebar in [None, Some(Sidebar::Thumbnails), None] {
                    harness.deliver(vec![Message::ShowSidebar(sidebar)]);
                    harness.settle(vec![]);
                    harness.zoom(Zoom::FitWidth);
                    let offset = harness.offset();
                    let viewer = harness.viewer();
                    let first = viewer.layout.page_area(0).unwrap();
                    let last = match mode {
                        ViewMode::TwoPages => viewer.layout.page_area(1).unwrap(),
                        _ => first,
                    };
                    let left = first.x - offset.x;
                    let right = viewer.view.width - TRACK - (last.right() - offset.x);
                    let case = format!(
                        "{screen} {width}, {mode:?}, sidebar {}",
                        if sidebar.is_some() { "open" } else { "closed" }
                    );
                    assert!(
                        (left - right).abs() <= 0.5,
                        "{case}: {left} left of the page and {right} from it to the scroll bar"
                    );
                    assert!(
                        (4.0..=4.5).contains(&left) && (4.0..=4.5).contains(&right),
                        "{case}: the page nearly touches both sides ({left} and {right})"
                    );
                    assert!(
                        viewer.layout.content.width <= viewer.view.width + 0.01,
                        "{case}: nothing to scroll sideways"
                    );
                }
            }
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
/// Lays the window out and draws it, as each frame of a drag does (the
/// window measures its canvas and cards as they are drawn), and returns
/// its labels where they were drawn.
fn drawn(harness: &mut Harness) -> Vec<(String, Rectangle)> {
    let root = ui::title_strip(
        harness.title_bar,
        Message::DismissNotice,
        Some(0),
        harness.pdf.view(),
    );
    let mut view = UserInterface::build(
        root,
        harness.size,
        harness.cache.take().unwrap_or_default(),
        &mut harness.renderer,
    );
    let mut labels = Labels(Vec::new());
    view.operate(&harness.renderer, &mut labels);
    view.draw(
        &mut harness.renderer,
        &iced::Theme::Light,
        &iced::advanced::renderer::Style {
            text_color: iced::Color::BLACK,
        },
        mouse::Cursor::Unavailable,
    );
    harness.cache = Some(view.into_cache());
    labels.0
}
/// Wish 163, the reader: "swap the add pdf to tab and add pdf to current pdf when
/// dragging a file to it". Dragging a file over an open PDF shows Add to
/// This PDF as the left card and Open in New Tab as the right one, where
/// iced draws them, and a drop on each does what its label says: on the
/// left adds to this PDF, on the right opens a tab. Holding Control picks
/// Add to This PDF wherever the pointer is. A drop on the wrong card would
/// add pages to the wrong document, so this reads the drawn labels.
#[test]
fn the_add_card_is_on_the_left_and_drops_follow_the_drawn_cards() {
    fn label(labels: &[(String, Rectangle)], name: &str) -> Rectangle {
        labels
            .iter()
            .rev()
            .find(|(text, _)| text == name)
            .unwrap_or_else(|| panic!("no {name} card drawn"))
            .1
    }
    const ADD: &str = "Add to This PDF";
    const OPEN: &str = "Open in New Tab";
    for width in [760.0, 1100.0, 1512.0] {
        let mut harness = Harness::new(Size::new(width, 800.0));
        drawn(&mut harness);
        let canvas = harness.pdf.canvas_bounds.get();
        assert!(canvas.width > 100.0, "the page canvas is laid out");
        let middle = (canvas.center_x(), canvas.center_y());
        harness.pdf.set_canvas_drop_preview(Some(middle), 1);
        let labels = drawn(&mut harness);
        let (add, open) = (label(&labels, ADD), label(&labels, OPEN));
        assert!(
            add.x + add.width < open.x,
            "{width}: {ADD} is the left card ({add:?}), {OPEN} the right ({open:?})"
        );
        let (left, right) = drag_ui::drop_card_bounds(canvas);
        assert!(left.contains(add.center()) && right.contains(open.center()));
        for (modifiers, (x, y), card, target) in [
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
            // Leaving the card is no longer a request to insert pages.
            (
                Modifiers::default(),
                (left.x - 10.0, left.center_y()),
                None,
                DropTarget::OpenInNewTab,
            ),
            // In the gap, nearer the open card, opens a tab.
            (
                Modifiers::default(),
                (right.x - 4.0, right.center_y()),
                None,
                DropTarget::OpenInNewTab,
            ),
            (
                Modifiers::CTRL,
                (open.center_x(), open.center_y()),
                Some(drag_ui::CanvasDropCard::AddToThisPdf),
                DropTarget::AddToThisPdf,
            ),
        ] {
            harness.pdf.modifiers = modifiers;
            harness.pdf.set_canvas_drop_preview(Some((x, y)), 1);
            // Laid out again, as each drag move is, so the cards are measured.
            drawn(&mut harness);
            harness.pdf.set_canvas_drop_preview(Some((x, y)), 1);
            let case = format!("{width}, {modifiers:?} at ({x}, {y})");
            assert_eq!(
                harness.pdf.canvas_drop_hover.and_then(|hover| hover.card),
                card,
                "{case}: the highlighted card"
            );
            assert_eq!(
                harness.pdf.take_drop_target(x, y, false),
                target,
                "{case}: the drop"
            );
        }
        harness.pdf.modifiers = Modifiers::default();
    }
}

/// Wish 169, the reader on the drop cards in a narrow window with the sidebar
/// open: "very ugly please fix this", then "make sure it looks good on all
/// sizes of the windows". A card's second line wrapped, and the hint wrapped
/// and spilled out of its pill. Across window widths from Cove's smallest
/// (420 pt) to full screen, heights from its smallest (320 pt) to full
/// screen, sidebar open and closed, with Cove's own fonts: each line of the
/// two cards and of the hint is one line that fits the room it has, inside
/// its card; the cards and the hint stay inside the canvas; the hint's pill
/// starts a full 14 pt below the cards; and hovering each card's title
/// highlights that card.
#[test]
fn drop_cards_and_hint_fit_neatly_at_every_window_size() {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for file in ui::font::files().chain(ui::reading::fonts()) {
            system.load_font(file);
        }
    });
    fn natural(line: &str, size: f32, font: iced::Font) -> f32 {
        use iced::advanced::graphics::text::Paragraph;
        use iced::advanced::text::{self, Paragraph as _};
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
    }
    const ADD: [&str; 2] = ["Add to This PDF", "Add to PDF"];
    const OPEN: [&str; 2] = ["Open in New Tab", "New Tab"];
    const PILL: f32 = 30.0;
    const GAP: f32 = 14.0;
    let mut checked = 0;
    for width in [420.0, 480.0, 560.0, 640.0, 756.0, 900.0, 1100.0, 1512.0] {
        for height in [320.0, 400.0, 560.0, 800.0, 982.0] {
            for sidebar in [false, true] {
                let mut harness = Harness::new(Size::new(width, height));
                if sidebar {
                    harness.deliver(vec![Message::ShowSidebar(Some(Sidebar::Thumbnails))]);
                    harness.settle(vec![]);
                }
                drawn(&mut harness);
                let canvas = harness.pdf.canvas_bounds.get();
                let case = format!(
                    "{width} × {height}, sidebar {}, canvas {} × {}",
                    if sidebar { "open" } else { "closed" },
                    canvas.width,
                    canvas.height
                );
                let middle = (canvas.center_x(), canvas.center_y());
                harness.pdf.set_canvas_drop_preview(Some(middle), 1);
                drawn(&mut harness);
                let labels = drawn(&mut harness);
                let (add_card, open_card) = drag_ui::drop_card_bounds(canvas);
                let cards = [add_card, open_card];
                let lowest = add_card
                    .y
                    .max(open_card.y)
                    .max(add_card.y + add_card.height)
                    .max(open_card.y + open_card.height);
                for card in cards {
                    assert!(
                        card.x >= canvas.x
                            && card.x + card.width <= canvas.x + canvas.width
                            && card.y >= canvas.y,
                        "{case}: a card runs out of the canvas: {card:?}"
                    );
                }
                let find = |names: [&str; 2]| {
                    labels
                        .iter()
                        .find(|(text, _)| names.contains(&text.as_str()))
                        .unwrap_or_else(|| panic!("{case}: no {} card", names[0]))
                        .1
                };
                let (add, open) = (find(ADD), find(OPEN));
                assert!(
                    add_card.contains(add.center()),
                    "{case}: {ADD:?} is the add card"
                );
                assert!(
                    open_card.contains(open.center()),
                    "{case}: {OPEN:?} is the open card"
                );
                let mut lines = 0;
                let mut hint = None;
                for (text, bounds) in &labels {
                    let card = cards.iter().find(|card| card.contains(bounds.center()));
                    let below = bounds.y > lowest
                        && bounds.y < lowest + GAP + PILL + 40.0
                        && canvas.contains(bounds.center());
                    if card.is_none() && !below {
                        continue;
                    }
                    lines += 1;
                    assert!(
                        bounds.height < 25.0,
                        "{case}: \"{text}\" wraps ({} tall)",
                        bounds.height
                    );
                    // One line of text is 1.3 times its size tall.
                    let size = bounds.height / 1.3;
                    let font = if ADD.contains(&text.as_str()) || OPEN.contains(&text.as_str()) {
                        crate::ui::reading::name_font()
                    } else {
                        ui::font::TEXT
                    };
                    let wide = natural(text, size, font);
                    assert!(
                        wide <= bounds.width + 0.5,
                        "{case}: \"{text}\" is {wide} wide in {} of room",
                        bounds.width
                    );
                    match card {
                        Some(card) => assert!(
                            bounds.x >= card.x + 8.0
                                && bounds.x + bounds.width <= card.x + card.width - 8.0
                                && bounds.y >= card.y + 2.0
                                && bounds.y + bounds.height <= card.y + card.height - 2.0,
                            "{case}: \"{text}\" ({bounds:?}) runs to the edge of {card:?}"
                        ),
                        None => hint = Some(*bounds),
                    }
                }
                assert_eq!(
                    lines, 5,
                    "{case}: two titles, two lines under them, one hint"
                );
                let hint = hint.expect("the hint");
                assert!(
                    hint.x >= canvas.x + 8.0
                        && hint.x + hint.width <= canvas.x + canvas.width - 8.0,
                    "{case}: the hint stays in the canvas"
                );
                let pill_top = hint.center_y() - PILL / 2.0;
                assert!(
                    pill_top >= lowest + GAP - 0.5,
                    "{case}: the hint's pill starts {} below the cards",
                    pill_top - lowest
                );
                assert!(
                    pill_top + PILL <= canvas.y + canvas.height,
                    "{case}: the hint's pill runs out of the canvas"
                );
                for (at, card) in [
                    (add, drag_ui::CanvasDropCard::AddToThisPdf),
                    (open, drag_ui::CanvasDropCard::OpenInNewTab),
                ] {
                    let at = (at.center_x(), at.center_y());
                    harness.pdf.set_canvas_drop_preview(Some(at), 1);
                    drawn(&mut harness);
                    harness.pdf.set_canvas_drop_preview(Some(at), 1);
                    assert_eq!(
                        harness.pdf.canvas_drop_hover.and_then(|hover| hover.card),
                        Some(card),
                        "{case}: hovering its title highlights the card"
                    );
                    assert_eq!(
                        harness.pdf.take_drop_target(at.0, at.1, false),
                        match card {
                            drag_ui::CanvasDropCard::AddToThisPdf => DropTarget::AddToThisPdf,
                            drag_ui::CanvasDropCard::OpenInNewTab => DropTarget::OpenInNewTab,
                        },
                        "{case}: a drop on its title does what it says"
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 80);
}

/// Wish 186: a Cove window of several PDFs over this PDF's pages can only
/// open them here as tabs, so only the Open in New Tabs card comes up: one
/// card, its lines on one line each inside it, all inside the canvas, at
/// every window size. The pointer on it is on it (never on an Add card
/// that is not there); once chosen, a drop on it opens the tabs.
#[test]
fn a_window_of_several_pdfs_brings_up_only_open_in_new_tabs_and_it_fits() {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for file in ui::font::files().chain(ui::reading::fonts()) {
            system.load_font(file);
        }
    });
    const ADD: [&str; 2] = ["Add to This PDF", "Add to PDF"];
    const OPEN: [&str; 2] = ["Open in New Tabs", "New Tabs"];
    let cards = drag_ui::WindowCards::opens(3);
    let mut checked = 0;
    for width in [420.0, 560.0, 756.0, 1100.0, 1512.0] {
        for height in [320.0, 560.0, 982.0] {
            for sidebar in [false, true] {
                let mut harness = Harness::new(Size::new(width, height));
                if sidebar {
                    harness.deliver(vec![Message::ShowSidebar(Some(Sidebar::Thumbnails))]);
                    harness.settle(vec![]);
                }
                drawn(&mut harness);
                let canvas = harness.pdf.canvas_bounds.get();
                let case = format!(
                    "{width} × {height}, sidebar {}",
                    if sidebar { "open" } else { "closed" }
                );
                let middle = (canvas.center_x(), canvas.center_y());
                let _ = harness
                    .pdf
                    .window_drag_over(Some(middle), cards, false, 0.0);
                drawn(&mut harness);
                let labels = drawn(&mut harness);
                assert!(
                    !labels.iter().any(|(text, _)| ADD.contains(&text.as_str())),
                    "{case}: no Add to This PDF card for several PDFs"
                );
                assert!(
                    labels.iter().any(|(text, _)| OPEN.contains(&text.as_str())),
                    "{case}: no Open in New Tabs card: {labels:?}"
                );
                let card = harness.pdf.open_drop_card_bounds.get();
                assert!(
                    card.width > 1.0
                        && card.x >= canvas.x
                        && card.x + card.width <= canvas.x + canvas.width
                        && card.y >= canvas.y
                        && card.y + card.height <= canvas.y + canvas.height,
                    "{case}: the card {card:?} stays in the canvas {canvas:?}"
                );
                // The card the app aims at is the card drawn.
                let aimed = drag_ui::join_card_bounds(canvas.size())
                    + iced::Vector::new(canvas.x, canvas.y);
                assert!(
                    (aimed.x - card.x).abs() < 1.0
                        && (aimed.y - card.y).abs() < 1.0
                        && (aimed.width - card.width).abs() < 1.0
                        && (aimed.height - card.height).abs() < 1.0,
                    "{case}: aimed at {aimed:?}, drawn at {card:?}"
                );
                for (text, bounds) in &labels {
                    if !card.contains(bounds.center()) {
                        continue;
                    }
                    assert!(bounds.height < 25.0, "{case}: \"{text}\" wraps");
                    assert!(
                        bounds.x >= card.x + 8.0
                            && bounds.x + bounds.width <= card.x + card.width - 8.0,
                        "{case}: \"{text}\" ({bounds:?}) runs to the edge of {card:?}"
                    );
                }
                let at = (card.center_x(), card.center_y());
                assert_eq!(
                    harness.pdf.window_drop_spot(at.0, at.1),
                    Some(DropTarget::OpenInNewTab),
                    "{case}: the pointer on the card is on it"
                );
                let add = drag_ui::drop_card_bounds(canvas).0;
                if !card.contains(add.center()) {
                    assert_eq!(
                        harness.pdf.window_drop_spot(add.center_x(), add.center_y()),
                        None,
                        "{case}: nothing where Add would be"
                    );
                }
                let _ = harness.pdf.window_drag_over(Some(at), cards, true, 1.0);
                assert_eq!(
                    harness.pdf.window_drop_target(at.0, at.1),
                    Some(DropTarget::OpenInNewTab),
                    "{case}: a drop on it opens the tabs"
                );
                assert!(!harness.pdf.has_canvas_drop_overlay());
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 30);
}

/// Wish 172: a photo or drawing in another Cove window, resting over this
/// PDF's pages, can only be added here, so only the Add to This PDF card
/// comes up: one card, its lines on one line each inside it, with the hint
/// below, all inside the canvas, at every window size. Until the pointer
/// moves after the cards come up, no card is highlighted and letting go
/// takes nothing; once it has, a drop on the card adds and a drop where
/// Open in New Tab would be takes nothing.
#[test]
fn a_photo_window_resting_on_a_pdf_brings_up_only_add_and_it_fits() {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for file in ui::font::files().chain(ui::reading::fonts()) {
            system.load_font(file);
        }
    });
    const ADD: [&str; 2] = ["Add to This PDF", "Add to PDF"];
    const OPEN: [&str; 2] = ["Open in New Tab", "New Tab"];
    let mut checked = 0;
    for width in [420.0, 560.0, 756.0, 1100.0, 1512.0] {
        for height in [320.0, 560.0, 982.0] {
            for sidebar in [false, true] {
                let mut harness = Harness::new(Size::new(width, height));
                if sidebar {
                    harness.deliver(vec![Message::ShowSidebar(Some(Sidebar::Thumbnails))]);
                    harness.settle(vec![]);
                }
                drawn(&mut harness);
                let canvas = harness.pdf.canvas_bounds.get();
                let case = format!(
                    "{width} × {height}, sidebar {}",
                    if sidebar { "open" } else { "closed" }
                );
                let middle = (canvas.center_x(), canvas.center_y());
                let _ = harness.pdf.window_drag_over(
                    Some(middle),
                    drag_ui::WindowCards::ADD_ONLY,
                    false,
                    0.0,
                );
                drawn(&mut harness);
                let labels = drawn(&mut harness);
                assert!(
                    !labels.iter().any(|(text, _)| OPEN.contains(&text.as_str())),
                    "{case}: no Open in New Tab card for a photo"
                );
                let add = labels
                    .iter()
                    .find(|(text, _)| ADD.contains(&text.as_str()))
                    .unwrap_or_else(|| panic!("{case}: no Add to This PDF card"))
                    .1;
                let card = harness.pdf.add_drop_card_bounds.get();
                assert!(
                    card.width > 1.0
                        && card.x >= canvas.x
                        && card.x + card.width <= canvas.x + canvas.width
                        && card.y >= canvas.y
                        && card.y + card.height <= canvas.y + canvas.height,
                    "{case}: the card {card:?} stays in the canvas {canvas:?}"
                );
                for (text, bounds) in &labels {
                    if !card.contains(bounds.center()) {
                        continue;
                    }
                    assert!(bounds.height < 25.0, "{case}: \"{text}\" wraps");
                    assert!(
                        bounds.x >= card.x + 8.0
                            && bounds.x + bounds.width <= card.x + card.width - 8.0
                            && bounds.y >= card.y + 2.0
                            && bounds.y + bounds.height <= card.y + card.height - 2.0,
                        "{case}: \"{text}\" ({bounds:?}) runs to the edge of {card:?}"
                    );
                }
                // Resting: nothing chosen, nothing taken.
                let at = (add.center_x(), add.center_y());
                let _ = harness.pdf.window_drag_over(
                    Some(at),
                    drag_ui::WindowCards::ADD_ONLY,
                    false,
                    0.0,
                );
                assert_eq!(
                    harness.pdf.window_drop_target(at.0, at.1),
                    None,
                    "{case}: letting go before choosing only moves the window"
                );
                // Moved onto the card: it adds.
                let _ = harness.pdf.window_drag_over(
                    Some(at),
                    drag_ui::WindowCards::ADD_ONLY,
                    true,
                    0.0,
                );
                drawn(&mut harness);
                let _ = harness.pdf.window_drag_over(
                    Some(at),
                    drag_ui::WindowCards::ADD_ONLY,
                    true,
                    0.0,
                );
                assert_eq!(
                    harness.pdf.canvas_drop_hover.and_then(|hover| hover.card),
                    Some(drag_ui::CanvasDropCard::AddToThisPdf),
                    "{case}: the card is highlighted"
                );
                assert_eq!(
                    harness.pdf.window_drop_target(at.0, at.1),
                    Some(DropTarget::AddToThisPdf),
                    "{case}: a drop on it adds"
                );
                // Where Open in New Tab would be for a PDF: nothing.
                let open = drag_ui::drop_card_bounds(canvas).1;
                let away = (open.x + open.width - 4.0, open.y + open.height - 4.0);
                if !card.contains(iced::Point::new(away.0, away.1)) {
                    let _ = harness.pdf.window_drag_over(
                        Some(away),
                        drag_ui::WindowCards::ADD_ONLY,
                        true,
                        0.0,
                    );
                    drawn(&mut harness);
                    let _ = harness.pdf.window_drag_over(
                        Some(away),
                        drag_ui::WindowCards::ADD_ONLY,
                        true,
                        0.0,
                    );
                    assert_eq!(
                        harness.pdf.window_drop_target(away.0, away.1),
                        None,
                        "{case}: off the card nothing is taken"
                    );
                }
                assert!(!harness.pdf.has_canvas_drop_overlay());
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 30);
}
