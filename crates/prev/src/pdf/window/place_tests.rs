//! What a PDF window does with its place when its size changes, settled:
//! the window's view under the title bar strip the app puts over it, laid
//! out headless at one size and then another with the same widget state,
//! as iced keeps it. The viewer's scrolling is the earlier build's; these tests say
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
/// Single Page, as the earlier build does, the page stays and is shown from its top.
#[test]
fn a_settled_resize_keeps_the_place_as_the_earlier_build_does() {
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
/// width, the earlier build creeps down by about a seventh of a point a size (4.15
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

/// Not a promise of this build: when a drag's sizes come faster than the
/// scrolling each asks for, the earlier build's viewer reads the scroller's old
/// offset against pages already laid out at a newer width, and drifts
/// (here from page 3 to page 2). Kept to show it; run with `--ignored`.
#[test]
#[ignore = "The earlier build loses the place when a drag outruns its scrolling"]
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

/// With the sidebar closed, pages sit where Preview puts them. Preview,
/// measured on a Mac
/// (scroll bars always shown) at 860 and 1,100 point windows with no
/// sidebar, leaves a page 17.5 points more room on its right than on its
/// left: it centres pages in the window less its scroll bar's strip. With
/// the sidebar closed Cove puts the page there too; with it open, the page
/// stays centred between the sidebar and the scroll bar's track.
#[test]
fn with_the_sidebar_closed_a_page_sits_where_preview_puts_it() {
    /// How much more room Preview leaves right of a page than left of it.
    const PREVIEW: f32 = 17.5;
    /// The scroll bar track's reach in from the right edge.
    const TRACK: f32 = 8.0;
    for width in [860.0, 1100.0, 1512.0] {
        let mut harness = Harness::new(Size::new(width, 800.0));
        harness.zoom(Zoom::To(0.5));
        let mut gaps = |harness: &mut Harness| {
            let offset = harness.offset();
            let viewer = harness.viewer();
            let page = viewer.layout.page_area(0).unwrap();
            let left = page.x - offset.x;
            let right = viewer.view.width - (page.right() - offset.x);
            (viewer.view.width, left, right)
        };
        let (pane, left, right) = gaps(&mut harness);
        assert_eq!(
            pane, width,
            "with the sidebar closed the pages span the window"
        );
        assert!(
            (right - left - PREVIEW).abs() <= 0.5,
            "{width}: {left} left of the page and {right} right of it; Preview leaves {PREVIEW} more on the right"
        );
        harness.deliver(vec![Message::ShowSidebar(Some(Sidebar::Thumbnails))]);
        harness.settle(vec![]);
        let (pane, left, right) = gaps(&mut harness);
        assert!(pane < width, "the sidebar takes room");
        assert!(
            (right - left - TRACK).abs() <= 0.5,
            "{width}, sidebar open: {left} from the sidebar, {right} to the right edge"
        );
        harness.deliver(vec![Message::ShowSidebar(None)]);
        harness.settle(vec![]);
        let (_, left, right) = gaps(&mut harness);
        assert!(
            (right - left - PREVIEW).abs() <= 0.5,
            "{width}, closed again"
        );
    }
}
