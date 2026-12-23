//! Full screen frame by frame: the window drawn as pixels after every step
//! in and out, with page renders released only when a test asks.

use super::*;
use std::time::{Duration, Instant};

const LETTER: (f32, f32) = (612.0, 792.0);
const A4: (f32, f32) = (595.0, 842.0);
const LANDSCAPE: (f32, f32) = (792.0, 612.0);
const SCALE: f32 = 1.0;
const FRAME: Duration = Duration::from_nanos(8_333_333);
const SETTLE: usize = 40;

const COLOURS: [[u8; 3]; 12] = [
    [230, 60, 60],
    [60, 160, 70],
    [60, 90, 220],
    [230, 160, 30],
    [150, 60, 200],
    [30, 170, 190],
    [220, 90, 170],
    [130, 130, 30],
    [240, 130, 100],
    [90, 210, 150],
    [110, 110, 190],
    [200, 200, 60],
];

const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

const MIXED_PACKET: [(f32, f32); 10] = [
    LETTER, LETTER, LETTER, LETTER, A4, LETTER, LANDSCAPE, LETTER, LETTER, LETTER,
];
const LANDSCAPE_PACKET: [(f32, f32); 6] = [LETTER, LETTER, LETTER, LANDSCAPE, LETTER, LETTER];

pub(super) fn banded(path: &Path, sizes: &[(f32, f32)]) {
    let mut doc = prev_pdf::PictureDocument::new();
    for (index, &(width, height)) in sizes.iter().enumerate() {
        let (w, h) = ((width / 4.0) as u32, (height / 4.0) as u32);
        let [r, g, b] = COLOURS[index % COLOURS.len()];
        let mut pixels = [r, g, b, 255].repeat((w * h) as usize);
        let number = (index + 1).to_string();
        for (left, top) in [(8, 8), (w / 2 - 12, h / 2 - 15)] {
            for (n, digit) in number.bytes().enumerate() {
                for (row, bits) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
                    for col in (0..3).filter(|c| bits & (4 >> c) != 0) {
                        for dy in 0..6 {
                            for dx in 0..6 {
                                let x = left + (n as u32 * 4 + col) * 6 + dx;
                                let y = top + row as u32 * 6 + dy;
                                if x < w && y < h {
                                    let at = ((y * w + x) * 4) as usize;
                                    pixels[at..at + 3].copy_from_slice(&[0, 0, 0]);
                                }
                            }
                        }
                    }
                }
            }
        }
        let bitmap = prev_pdf::engine::Bitmap {
            width: w,
            height: h,
            pixels,
        };
        doc.add(
            &bitmap,
            PageSize::new(width, height),
            Rect::new(0., 0., width, height),
        )
        .unwrap();
    }
    std::fs::write(path, doc.finish().unwrap()).unwrap();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Sharp,
    StandIn,
    Preview,
    White,
}

#[derive(Debug, Clone)]
pub(super) struct Shot {
    pub label: String,
    pub page: Option<usize>,
    pub blank: bool,
    pub looks: Vec<(usize, Look)>,
    pub place: Option<(usize, Point)>,
    pub offset: Vector,
    pub size: Size,
    pub title_bar: f32,
    pub chrome: Vec<[u8; 3]>,
}

fn page_of(pixel: [u8; 3]) -> Option<usize> {
    COLOURS.iter().position(|c| {
        c.iter()
            .zip(pixel)
            .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 24)
    })
}

fn rgb_moved(a: &[u8; 3], b: &[u8; 3]) -> bool {
    a.iter()
        .zip(b)
        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
        .sum::<i32>()
        > 48
}

pub(super) struct Film {
    pub app: App,
    pub shots: Vec<Shot>,
    pub start: usize,
    pub settle: usize,
    laid_out: Size,
    clock: Instant,
}

impl Film {
    pub fn open(sizes: &[(f32, f32)]) -> Self {
        load_test_fonts();
        let app = App::open_with(
            "banded.pdf",
            |path| banded(path, sizes),
            |app, opening| app.hold(opening),
        );
        let laid_out = app.size;
        let mut film = Self {
            app,
            shots: Vec::new(),
            start: 0,
            settle: SETTLE,
            laid_out,
            clock: Instant::now(),
        };
        film.release("open");
        film
    }

    fn poll(&mut self) {
        let App {
            held,
            ready,
            pending,
            ..
        } = &mut self.app;
        let Some(held) = held else { return };
        held.pool.run_until_stalled();
        while let Ok(action) = held.receiver.try_recv() {
            match action {
                iced_runtime::Action::Widget(op) => pending.push(op),
                iced_runtime::Action::Output(msg) => ready.push(msg),
                _ => {}
            }
        }
    }

    fn sharp(&self) -> bool {
        let Some(v) = self.app.pdf().viewer() else {
            return false; // Still opening.
        };
        v.layout
            .visible_pages(&v.view)
            .into_iter()
            .all(|page| v.page_tiles_ready(page))
    }

    pub fn release(&mut self, label: &str) {
        let started = Instant::now();
        let mut quiet = Instant::now();
        loop {
            self.poll();
            if !self.app.ready.is_empty() {
                self.about_to_wait(vec![]);
                self.redraw(label);
                quiet = Instant::now();
                continue;
            }
            if quiet.elapsed() > Duration::from_millis(40) && self.sharp() {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the renders never finished:\n{}",
                self.table()
            );
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn about_to_wait(&mut self, events: Vec<Event>) {
        let size = std::mem::replace(&mut self.app.size, self.laid_out);
        let mut messages = self.app.pass(&events);
        self.app.size = size;
        messages.append(&mut self.app.ready);
        self.app.deliver(messages);
    }

    pub fn surface(&mut self, size: Size) {
        self.app.size = size;
        self.about_to_wait(vec![Event::Window(iced::window::Event::Resized(size))]);
    }

    pub fn title_bar(&mut self, height: f32, fullscreen: bool) {
        let size = self.app.size;
        let w = self.app.window_mut();
        w.title_bar = height;
        w.size = size;
        w.show_fullscreen(fullscreen);
    }

    pub fn redraw(&mut self, label: &str) {
        self.laid_out = self.app.size;
        self.clock += FRAME;
        let redraw = Event::Window(iced::window::Event::RedrawRequested(self.clock));
        for round in 0..3 {
            let messages = self.app.pass(std::slice::from_ref(&redraw));
            if messages.is_empty() {
                break;
            }
            if round == 2 {
                self.app.ready.extend(messages);
                break;
            }
            self.app.deliver(messages);
        }
        self.capture(label);
    }

    fn capture(&mut self, label: &str) {
        if self.app.pdf().viewer().is_none() {
            return; // Still opening.
        }
        let App {
            prev,
            id,
            renderer,
            cache,
            size,
            ..
        } = &mut self.app;
        let theme = prev.theme(*id).unwrap_or(iced::Theme::Light);
        let mut ui = UserInterface::build(
            prev.view(*id),
            *size,
            cache.take().unwrap_or_default(),
            renderer,
        );
        let mut scrollers = Scrollers::default();
        ui.operate(renderer, &mut scrollers);
        ui.draw(
            renderer,
            &theme,
            &iced::advanced::renderer::Style::default(),
            mouse::Cursor::Unavailable,
        );
        let (width, height) = ((size.width * SCALE) as u32, (size.height * SCALE) as u32);
        let pixels = renderer.screenshot(Size::new(width, height), SCALE, iced::Color::WHITE);
        *cache = Some(ui.into_cache());
        let size = *size;
        let (bounds, _, offset) = scrollers
            .0
            .into_iter()
            .max_by(|a, b| a.1.area().total_cmp(&b.1.area()))
            .expect("a scroller");
        let at = |x: f32, y: f32| -> Option<[u8; 3]> {
            let (x, y) = ((x * SCALE) as i64, (y * SCALE) as i64);
            (x >= 0 && y >= 0 && x < i64::from(width) && y < i64::from(height)).then(|| {
                let i = ((y as u32 * width + x as u32) * 4) as usize;
                [pixels[i], pixels[i + 1], pixels[i + 2]]
            })
        };
        let centre = bounds.center();
        let page = (0..80).find_map(|step| {
            let d = step as f32 * 2.0;
            [(0.0, d), (0.0, -d), (d, 0.0), (-d, 0.0)]
                .into_iter()
                .find_map(|(dx, dy)| at(centre.x + dx, centre.y + dy).and_then(page_of))
        });
        let blank = !(0..)
            .map(|n| bounds.y + n as f32 * 6.0)
            .take_while(|&y| y < bounds.y + bounds.height)
            .any(|y| {
                (0..)
                    .map(|n| bounds.x + n as f32 * 6.0)
                    .take_while(|&x| x < bounds.x + bounds.width)
                    .any(|x| at(x, y).and_then(page_of).is_some())
            });
        let mut chrome = Vec::with_capacity((height.div_ceil(2) * width.div_ceil(2)) as usize);
        for y in (0..height).step_by(2) {
            let py = y as f32 / SCALE;
            let in_y = py >= bounds.y && py < bounds.y + bounds.height;
            for x in (0..width).step_by(2) {
                let px = x as f32 / SCALE;
                let inside = in_y && px >= bounds.x && px < bounds.x + bounds.width;
                chrome.push(if inside {
                    [0; 3]
                } else {
                    let i = ((y * width + x) * 4) as usize;
                    [pixels[i], pixels[i + 1], pixels[i + 2]]
                });
            }
        }
        let title_bar = self.app.window().title_bar;
        let viewer = self.app.viewer();
        let view = prev::pdf::layout::Area {
            x: offset.x,
            y: offset.y,
            width: bounds.width,
            height: bounds.height,
        };
        let looks = viewer
            .layout
            .visible_pages(&view)
            .into_iter()
            .map(|p| {
                let area = viewer.layout.page_area(p).unwrap();
                let tiles = prev::pdf::layout::visible_tiles(&area, &view, viewer.device_scale);
                let look = if tiles
                    .iter()
                    .all(|t| viewer.tile(&viewer.tile_key(p, t)).is_some())
                {
                    Look::Sharp
                } else if !viewer.stand_in_tiles(p).is_empty() {
                    Look::StandIn
                } else if viewer.previews.contains_key(&p) {
                    Look::Preview
                } else {
                    Look::White
                };
                (p, look)
            })
            .collect();
        self.shots.push(Shot {
            label: label.to_owned(),
            page,
            blank,
            looks,
            place: viewer.layout.hit_nearest(offset.x, offset.y),
            offset,
            size,
            title_bar,
            chrome,
        });
    }

    pub fn table(&self) -> String {
        self.shots
            .iter()
            .enumerate()
            .map(|(n, s)| {
                format!(
                    "{n:3} {:<22} {:>4}x{:<4} page {:?} blank {} offset {:>7.1},{:>7.1} place {:?} looks {:?}\n",
                    s.label,
                    s.size.width,
                    s.size.height,
                    s.page.map(|p| p + 1),
                    s.blank,
                    s.offset.x,
                    s.offset.y,
                    s.place.map(|(p, pt)| (p + 1, pt.x.round(), pt.y.round())),
                    s.looks.iter().map(|(p, l)| (p + 1, *l)).collect::<Vec<_>>()
                )
            })
            .collect()
    }

    fn enter_and_leave_fullscreen(&mut self, order: &str, renders: bool) {
        for shot in &mut self.shots {
            shot.chrome.clear();
        }
        self.start = self.shots.len();
        self.redraw("before");
        transition(self, true, order, renders);
        transition(self, false, order, renders);
    }
}

pub(super) fn transition(film: &mut Film, into: bool, order: &str, renders: bool) {
    let (from, to, strip) = if into {
        (WINDOW, FULL_SCREEN, 0.0)
    } else {
        (FULL_SCREEN, WINDOW, TITLE_BAR)
    };
    let step = |film: &mut Film, label: &str| {
        film.redraw(label);
        if renders {
            film.release(&format!("{label} render"));
        }
    };
    match order {
        "together" => {
            film.surface(to);
            film.title_bar(strip, into);
            step(film, "together");
        }
        "size first" => {
            film.surface(to);
            step(film, "size");
            film.title_bar(strip, into);
            step(film, "strip");
        }
        "strip first" => {
            film.title_bar(strip, into);
            step(film, "strip");
            film.surface(to);
            step(film, "size");
        }
        ramp => {
            let at_start = ramp.ends_with("start");
            if at_start {
                film.title_bar(strip, into);
            }
            for n in 1..=10 {
                let t = n as f32 / 10.0;
                film.surface(Size::new(
                    (from.width + (to.width - from.width) * t).round(),
                    (from.height + (to.height - from.height) * t).round(),
                ));
                step(film, &format!("ramp {n}"));
            }
            if !at_start {
                film.title_bar(strip, into);
                step(film, "strip");
            }
        }
    }
    film.redraw("idle");
    film.redraw("idle");
    film.release("render");
    for _ in 0..film.settle {
        film.redraw("settle");
    }
}

fn check_pages(film: &Film, what: &str) {
    let (page, point) = film.shots[film.start].place.expect("a place");
    let middle = film.shots[film.start].page;
    assert!(
        middle.is_some(),
        "{what}: no page in the middle to begin with"
    );
    for (n, shot) in film.shots.iter().enumerate().skip(film.start) {
        let at = || format!("{what}, frame {n} ({}):\n{}", shot.label, film.table());
        assert_eq!(shot.page, middle, "{}", at());
        assert!(!shot.blank, "{}", at());
        let (shown, here) = shot.place.expect("a place");
        assert_eq!(shown, page, "{}", at());
        assert!((here.y - point.y).abs() <= 1.5, "{}", at());
        assert!(
            shot.looks.iter().all(|(_, l)| *l != Look::White),
            "{}",
            at()
        );
    }
}

fn where_moved(a: &[[u8; 3]], b: &[[u8; 3]], size: Size) -> String {
    let cols =
        (size.width * SCALE) as usize / 2 + usize::from((size.width * SCALE) as usize % 2 == 1);
    let mut cells = std::collections::BTreeMap::<(usize, usize), usize>::new();
    for (i, (pa, pb)) in a.iter().zip(b).enumerate() {
        if rgb_moved(pa, pb) {
            let (x, y) = ((i % cols) * 2, (i / cols) * 2);
            *cells.entry((y / 100 * 100, x / 100 * 100)).or_default() += 1;
        }
    }
    format!("by (y, x) of 100-point cells: {cells:?}")
}

fn check_chrome(film: &Film, what: &str) {
    let shots = &film.shots[film.start..];
    let mut end = shots.len();
    while end > 0 {
        let last = &shots[end - 1];
        let mut first = end - 1;
        while first > 0
            && shots[first - 1].size == last.size
            && shots[first - 1].title_bar == last.title_bar
        {
            first -= 1;
        }
        for (n, shot) in shots.iter().enumerate().take(end).skip(first) {
            let moved = shot
                .chrome
                .iter()
                .zip(&last.chrome)
                .filter(|(a, b)| rgb_moved(a, b))
                .count();
            assert!(
                moved <= 1000,
                "{what}: frame {} ({}) differs from {} at {moved} points, {}:\n{}",
                film.start + n,
                shot.label,
                film.start + end - 1,
                where_moved(&shot.chrome, &last.chrome, last.size),
                film.table()
            );
        }
        end = first;
    }
}

struct FullscreenCase<'a> {
    label: &'a str,
    sizes: &'a [(f32, f32)],
    page: usize,
    x: f32,
    zoom: Option<Zoom>,
    sidebar: bool,
    renders: bool,
    chrome: bool,
    order: &'a str,
}

fn run_fullscreen(case: FullscreenCase<'_>) {
    let what = format!("{}, {}", case.label, case.order);
    let mut film = Film::open(case.sizes);
    if !case.chrome {
        film.settle = 2;
    } else if ui::component::floating_bars_enabled() {
        let id = film.app.id;
        film.app.deliver(vec![Message::Pointer(id, true)]);
        film.release("pointer");
    }
    if case.sidebar {
        film.app.shortcut(Action::Thumbnails);
        film.release("sidebar");
        for _ in 0..SETTLE {
            film.redraw("settle");
        }
    }
    if let Some(z) = case.zoom {
        film.app.tell_pdf(PdfMessage::Zoom(z));
    }
    go_to(&mut film.app, case.page, Some(Point::new(case.x, 150.0)));
    film.release("read");
    if !case.chrome {
        assert!(
            film.app.pdf().place_to_keep().is_some(),
            "{what}: place not kept"
        );
        if case.zoom.is_some() {
            assert!(film.app.offset().x > 0.0, "{what}: not scrolled sideways");
        }
    }
    film.enter_and_leave_fullscreen(case.order, case.renders);
    check_pages(&film, &what);
    if case.chrome {
        check_chrome(&film, &what);
    } else {
        assert_eq!(film.shots[film.start].page, Some(case.page), "{what}");
    }
}

macro_rules! fullscreen_tests {
    ($($name:ident => ($label:expr, $sizes:expr, $page:expr, $x:expr, $zoom:expr, $sidebar:expr, $renders:expr, $chrome:expr, $order:expr)),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                run_fullscreen(FullscreenCase {
                    label: $label, sizes: $sizes, page: $page, x: $x, zoom: $zoom,
                    sidebar: $sidebar, renders: $renders, chrome: $chrome, order: $order,
                });
            }
        )+
    };
}

fullscreen_tests!(
    fullscreen_shows_page_together => ("letter", &[LETTER; 10], 2, 0.0, None, false, false, true, "together"),
    fullscreen_shows_page_size_first => ("letter", &[LETTER; 10], 2, 0.0, None, false, false, true, "size first"),
    fullscreen_shows_page_strip_first => ("letter", &[LETTER; 10], 2, 0.0, None, false, false, true, "strip first"),
    fullscreen_shows_page_ramp_strip_at_start => ("letter", &[LETTER; 10], 2, 0.0, None, false, false, true, "ramp, strip at start"),
    fullscreen_shows_page_ramp_strip_at_end_with_renders => ("letter renders", &[LETTER; 10], 2, 0.0, None, false, true, true, "ramp, strip at end"),
    fullscreen_shows_page_size_first_with_renders => ("letter renders", &[LETTER; 10], 2, 0.0, None, false, true, true, "size first"),
    page_sidebar_stays_in_place_fullscreen_together => ("sidebar", &[LETTER; 10], 2, 0.0, None, true, false, true, "together"),
    page_sidebar_stays_in_place_fullscreen_size_first => ("sidebar", &[LETTER; 10], 2, 0.0, None, true, false, true, "size first"),
    page_sidebar_stays_in_place_fullscreen_strip_first => ("sidebar", &[LETTER; 10], 2, 0.0, None, true, false, true, "strip first"),
    mixed_a4_and_landscape_keeps_page_fullscreen_together => ("mixed A4+landscape", &MIXED_PACKET, 5, 0.0, None, false, false, false, "together"),
    mixed_a4_and_landscape_keeps_page_fullscreen_size_first => ("mixed A4+landscape", &MIXED_PACKET, 5, 0.0, None, false, false, false, "size first"),
    mixed_a4_and_landscape_keeps_page_fullscreen_strip_first => ("mixed A4+landscape", &MIXED_PACKET, 5, 0.0, None, false, false, false, "strip first"),
    landscape_among_portrait_keeps_page_fullscreen_together => ("landscape", &LANDSCAPE_PACKET, 2, 0.0, None, false, false, false, "together"),
    landscape_among_portrait_keeps_page_fullscreen_size_first => ("landscape", &LANDSCAPE_PACKET, 2, 0.0, None, false, false, false, "size first"),
    landscape_among_portrait_keeps_page_fullscreen_strip_first => ("landscape", &LANDSCAPE_PACKET, 2, 0.0, None, false, false, false, "strip first"),
    zoomed_300_sideways_keeps_page_fullscreen_together => ("300% sideways", &[LETTER; 6], 2, 150.0, Some(Zoom::To(3.0)), false, false, false, "together"),
    zoomed_300_sideways_keeps_page_fullscreen_size_first => ("300% sideways", &[LETTER; 6], 2, 150.0, Some(Zoom::To(3.0)), false, false, false, "size first"),
    zoomed_300_sideways_keeps_page_fullscreen_strip_first => ("300% sideways", &[LETTER; 6], 2, 150.0, Some(Zoom::To(3.0)), false, false, false, "strip first"),
);
