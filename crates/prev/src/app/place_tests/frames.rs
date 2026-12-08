//! Full screen frame by frame: the window drawn, as pixels, after every
//! step of the way in and out, in the order the iced event loop takes
//! them, with the pages' renders handed on only when a test says. Each
//! page of the test PDF is one bold colour with its number printed large,
//! so a frame shows which page is under the middle of the view, and
//! whether any page is there at all.
//!
//! Set `PREV_FRAMES` to a folder to have every frame written there as a
//! PNG.

use super::*;
use std::time::{Duration, Instant};

const LETTER: (f32, f32) = (612.0, 792.0);

/// Each page's colour, by index, none of them near white, grey or black.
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

/// Digits three blocks wide and five tall, a row per entry.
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

/// A PDF with a page of each of `sizes`, in points, each page filled
/// with its colour and its number printed large in black, at its top left
/// and in its middle.
pub(super) fn banded(path: &Path, sizes: &[(f32, f32)]) {
    let mut document = prev_pdf::PictureDocument::new();
    for (index, &(width, height)) in sizes.iter().enumerate() {
        let (w, h) = ((width / 4.0) as u32, (height / 4.0) as u32);
        let [r, g, b] = COLOURS[index % COLOURS.len()];
        let mut pixels = [r, g, b, 255].repeat((w * h) as usize);
        let number = (index + 1).to_string();
        let block = 6;
        let mut print = |left: u32, top: u32| {
            for (n, digit) in number.bytes().enumerate() {
                let glyph = DIGITS[usize::from(digit - b'0')];
                for (row, bits) in glyph.iter().enumerate() {
                    for column in 0..3 {
                        if bits & (4 >> column) == 0 {
                            continue;
                        }
                        for dy in 0..block {
                            for dx in 0..block {
                                let x = left + (n as u32 * 4 + column) * block + dx;
                                let y = top + row as u32 * block + dy;
                                if x < w && y < h {
                                    let at = ((y * w + x) * 4) as usize;
                                    pixels[at..at + 3].copy_from_slice(&[0, 0, 0]);
                                }
                            }
                        }
                    }
                }
            }
        };
        print(8, 8);
        print(w / 2 - 12, h / 2 - 15);
        let bitmap = prev_pdf::engine::Bitmap {
            width: w,
            height: h,
            pixels,
        };
        document
            .add(
                &bitmap,
                PageSize::new(width, height),
                Rect::new(0.0, 0.0, width, height),
            )
            .unwrap();
    }
    std::fs::write(path, document.finish().unwrap()).unwrap();
}

/// How a page in view is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    /// Every tile it shows, at the zoom it is shown at.
    Sharp,
    /// Some tiles still to come, with tiles from another zoom to stand in.
    StandIn,
    /// Some tiles still to come, with only its small preview under them.
    Preview,
    /// Some tiles still to come and nothing to stand in: white paper.
    White,
}

/// One frame as drawn.
#[derive(Debug, Clone)]
pub(super) struct Shot {
    pub label: String,
    /// The page whose colour is under the middle of the PDF's view.
    pub page: Option<usize>,
    /// No page's colour anywhere in the PDF's view.
    pub blank: bool,
    /// How each page in view is drawn.
    pub looks: Vec<(usize, Look)>,
    /// The page and point at the view's top-left corner, as drawn.
    pub place: Option<(usize, Point)>,
    pub offset: Vector,
    pub size: Size,
    /// The title bar's height prev had for the window.
    pub title_bar: f32,
    /// What the window shows outside the PDF's view: every other pixel
    /// of every other row, black inside the view.
    pub chrome: Vec<[u8; 3]>,
}

/// Device pixels per point a frame is drawn at. (The headless renderer
/// draws only part of the window at other scales.)
const SCALE: f32 = 1.0;

/// The page whose colour `pixel` is, if it is one.
fn page_of(pixel: [u8; 3]) -> Option<usize> {
    COLOURS.iter().position(|colour| {
        colour
            .iter()
            .zip(pixel)
            .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 24)
    })
}

/// A window of prev filmed frame by frame.
pub(super) struct Film {
    pub app: App,
    pub shots: Vec<Shot>,
    /// The first frame of the change that matters.
    pub start: usize,
    /// How many frames are drawn after each change once the renders are
    /// in, for anything still moving to come to rest.
    pub settle: usize,
    /// The size the window's widgets were last laid out at, which the
    /// event loop hands window events to until it redraws.
    laid_out: Size,
    name: String,
    /// The time each redraw is told it is: a frame of a 120 Hz display
    /// later each time, so animations move as they would on screen.
    clock: Instant,
}

/// A frame of the MacBook's 120 Hz display.
const FRAME: Duration = Duration::from_nanos(8_333_333);

impl Film {
    /// `sizes`, opened in a window with a title bar, its renders held.
    pub fn open(name: &str, sizes: &[(f32, f32)]) -> Self {
        // The interface's own fonts, as the app has them, loaded before
        // the first frame: loaded by another test part way through, they
        // would change the toolbar from one frame to the next.
        load_test_fonts();
        let app = App::open_with(
            "banded.pdf",
            |path| banded(path, sizes),
            |app, opening| {
                app.held = Some(Held::new());
                app.absorb(opening);
            },
        );
        let laid_out = app.size;
        let mut film = Self {
            app,
            shots: Vec::new(),
            start: 0,
            settle: SETTLE,
            laid_out,
            name: name.to_owned(),
            clock: Instant::now(),
        };
        film.release("open");
        film
    }

    /// Runs the held tasks as far as they go now, and moves what they
    /// have given to `ready`, or to `pending` for widget operations.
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
                iced_runtime::Action::Widget(operation) => pending.push(operation),
                iced_runtime::Action::Output(message) => ready.push(message),
                _ => {}
            }
        }
    }

    /// Whether every page in view has all its tiles at the current zoom.
    fn sharp(&self) -> bool {
        let viewer = self.app.pdf().viewer().unwrap();
        viewer
            .layout
            .visible_pages(&viewer.view)
            .into_iter()
            .all(|page| viewer.page_tiles_ready(page))
    }

    /// The renders finish and are handed on as they come, each batch
    /// followed by a frame, until every page in view is sharp.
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

    /// What has come in since the last turn of the event loop: `events`
    /// handed to the widgets as last laid out, then every message that
    /// came, to prev.
    fn about_to_wait(&mut self, events: Vec<Event>) {
        let size = self.app.size;
        self.app.size = self.laid_out;
        let mut messages = self.app.pass(&events);
        self.app.size = size;
        messages.append(&mut self.app.ready);
        self.app.deliver(messages);
    }

    /// macOS resizes the window to `size`.
    pub fn surface(&mut self, size: Size) {
        self.app.size = size;
        self.about_to_wait(vec![Event::Window(iced::window::Event::Resized(size))]);
    }

    /// prev learns of the title bar's `height` and whether the window is
    /// in full screen, as on `Message::Resized` and `Message::ModeKnown`.
    pub fn title_bar(&mut self, height: f32, fullscreen: bool) {
        let window = self.app.prev.windows.get_mut(&self.app.id).unwrap();
        window.title_bar = height;
        window.size = self.app.size;
        window.show_fullscreen(fullscreen);
    }

    /// A redraw, as iced's event loop does it: the widgets see the redraw
    /// up to three times, prev taking what they say in between, then the
    /// frame is drawn. What they say the third time waits for the next
    /// turn of the loop.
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

    /// The frame as the window shows it now.
    fn capture(&mut self, label: &str) {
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
            if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
                return None;
            }
            let i = ((y as u32 * width + x as u32) * 4) as usize;
            Some([pixels[i], pixels[i + 1], pixels[i + 2]])
        };
        let centre = bounds.center();
        // The nearest page colour to the middle, past any printed digit.
        let page = (0..80).find_map(|step| {
            let d = step as f32 * 2.0;
            [(0.0, d), (0.0, -d), (d, 0.0), (-d, 0.0)]
                .into_iter()
                .find_map(|(dx, dy)| at(centre.x + dx, centre.y + dy).and_then(page_of))
        });
        let mut blank = true;
        let mut y = bounds.y;
        'grid: while y < bounds.y + bounds.height {
            let mut x = bounds.x;
            while x < bounds.x + bounds.width {
                if at(x, y).and_then(page_of).is_some() {
                    blank = false;
                    break 'grid;
                }
                x += 6.0;
            }
            y += 6.0;
        }
        let chrome = {
            let inside = |x: u32, y: u32| {
                let (x, y) = (x as f32 / SCALE, y as f32 / SCALE);
                x >= bounds.x
                    && x < bounds.x + bounds.width
                    && y >= bounds.y
                    && y < bounds.y + bounds.height
            };
            let mut chrome = Vec::new();
            for y in (0..height).step_by(2) {
                for x in (0..width).step_by(2) {
                    let i = ((y * width + x) * 4) as usize;
                    chrome.push(if inside(x, y) {
                        [0; 3]
                    } else {
                        [pixels[i], pixels[i + 1], pixels[i + 2]]
                    });
                }
            }
            chrome
        };
        let title_bar = self.app.prev.windows[&self.app.id].title_bar;
        let viewer = self.app.pdf().viewer().unwrap();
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
            .map(|page| {
                let area = viewer.layout.page_area(page).unwrap();
                let tiles = prev::pdf::layout::visible_tiles(&area, &view, viewer.device_scale);
                let look = if tiles
                    .iter()
                    .all(|tile| viewer.tile(&viewer.tile_key(page, tile)).is_some())
                {
                    Look::Sharp
                } else if !viewer.stand_in_tiles(page).is_empty() {
                    Look::StandIn
                } else if viewer.previews.contains_key(&page) {
                    Look::Preview
                } else {
                    Look::White
                };
                (page, look)
            })
            .collect();
        let place = viewer.layout.hit_nearest(offset.x, offset.y);
        let shot = Shot {
            label: label.to_owned(),
            page,
            blank,
            looks,
            place,
            offset,
            size,
            title_bar,
            chrome,
        };
        if let Some(folder) = std::env::var_os("PREV_FRAMES") {
            let folder = PathBuf::from(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join(format!(
                "{}-{:03}-{}.png",
                self.name,
                self.shots.len(),
                label.replace(' ', "_")
            ));
            image::RgbaImage::from_raw(width, height, pixels)
                .unwrap()
                .save(file)
                .unwrap();
        }
        self.shots.push(shot);
    }

    /// Every frame so far, a line each.
    pub fn table(&self) -> String {
        self.shots
            .iter()
            .enumerate()
            .map(|(n, shot)| {
                format!(
                    "{n:3} {:<22} {:>4}x{:<4} page {:?} blank {} offset {:>7.1},{:>7.1} place {:?} looks {:?}\n",
                    shot.label,
                    shot.size.width,
                    shot.size.height,
                    shot.page.map(|page| page + 1),
                    shot.blank,
                    shot.offset.x,
                    shot.offset.y,
                    shot.place.map(|(page, point)| (page + 1, point.x.round(), point.y.round())),
                    shot.looks
                        .iter()
                        .map(|(page, look)| (page + 1, *look))
                        .collect::<Vec<_>>()
                )
            })
            .collect()
    }
}

/// The ways the window's size and title bar reach prev on the way into
/// full screen or out of it.
pub(super) const ORDERS: [&str; 5] = [
    "together",
    "size first",
    "strip first",
    "ramp, strip at start",
    "ramp, strip at end",
];

/// Into full screen (`into`) or out of it, the window's size and title
/// bar reaching prev in `order`, a frame drawn wherever the event loop
/// would draw one; with `renders`, the renders asked for along the way
/// finish between the animation's steps.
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
                let size = Size::new(
                    (from.width + (to.width - from.width) * t).round(),
                    (from.height + (to.height - from.height) * t).round(),
                );
                film.surface(size);
                step(film, &format!("ramp {n}"));
            }
            if !at_start {
                film.title_bar(strip, into);
                step(film, "strip");
            }
        }
    }
    // Nothing more comes for a frame or two, then the renders finish,
    // then half a second of frames.
    film.redraw("idle");
    film.redraw("idle");
    film.release("render");
    for _ in 0..film.settle {
        film.redraw("settle");
    }
}

/// Frames enough for anything that moves after a change to come to rest:
/// a third of a second.
const SETTLE: usize = 40;

/// A Letter packet of ten pages at Fit Width read on page 3, into full
/// screen and out in `order`; every frame from the start of the change.
pub(super) fn film_letter(order: &str, renders: bool, sidebar: bool) -> Film {
    let name = format!(
        "letter-{}{}{}",
        order.replace([' ', ','], ""),
        if renders { "-renders" } else { "" },
        if sidebar { "-sidebar" } else { "" }
    );
    let mut film = Film::open(&name, &[LETTER; 10]);
    if ui::component::floating_bars_enabled() {
        // The pointer over the window, so floating bars show.
        let id = film.app.id;
        film.app.deliver(vec![Message::Pointer(id, true)]);
        film.release("pointer");
    }
    if sidebar {
        film.app.shortcut(Action::Thumbnails);
        film.release("sidebar");
        for _ in 0..SETTLE {
            film.redraw("settle");
        }
    }
    film.app.tell_pdf(PdfMessage::GoTo {
        page: 2,
        point: Some(Point::new(0.0, 150.0)),
    });
    film.release("read");
    film.into_and_out(order, renders);
    film
}

impl Film {
    /// From the place read now: into full screen and out again in `order`.
    #[allow(clippy::wrong_self_convention)]
    fn into_and_out(&mut self, order: &str, renders: bool) {
        for shot in &mut self.shots {
            shot.chrome = Vec::new();
        }
        self.start = self.shots.len();
        self.redraw("before");
        transition(self, true, order, renders);
        transition(self, false, order, renders);
    }
}

/// Every frame from just before the change on shows the page being read
/// under the middle of the view, never page 1 and never an empty view, at
/// the place the change started from (to a point of rounding), drawn
/// sharp or with something standing in, never as white paper.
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
        for (_, look) in &shot.looks {
            assert_ne!(*look, Look::White, "{}", at());
        }
    }
}

/// At how many of their points two frames' surroundings of the pages
/// clearly differ.
fn moved(a: &[[u8; 3]], b: &[[u8; 3]]) -> usize {
    a.iter()
        .zip(b)
        .filter(|(a, b)| {
            a.iter()
                .zip(b.iter())
                .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                .sum::<i32>()
                > 48
        })
        .count()
}

/// Where two frames' surroundings of the pages differ, in points, by the
/// rows of a coarse grid.
fn where_moved(a: &[[u8; 3]], b: &[[u8; 3]], size: Size) -> String {
    let columns =
        (size.width * SCALE) as usize / 2 + usize::from((size.width * SCALE) as usize % 2 == 1);
    let mut cells = std::collections::BTreeMap::<(usize, usize), usize>::new();
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        let differ = a
            .iter()
            .zip(b.iter())
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
            .sum::<i32>()
            > 48;
        if differ {
            let (x, y) = ((i % columns) * 2, (i / columns) * 2);
            *cells.entry((y / 100 * 100, x / 100 * 100)).or_default() += 1;
        }
    }
    format!("by (y, x) of 100-point cells: {cells:?}")
}

/// Outside the PDF's view, nothing moves once the window has its new size
/// and title bar: every frame of each stretch of frames at one size and
/// title bar is drawn as the stretch's last, settled, frame is, but for a
/// pixel's nudge here and there (a thousand of the points compared, a
/// sixth of a percent of the window at most; a sidebar sliding in moves
/// many thousands).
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
            let moved = moved(&shot.chrome, &last.chrome);
            assert!(
                moved <= 1000,
                "{what}: frame {} ({}) differs from frame {} at {moved} points outside the pages, {}:\n{}",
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

/// A Letter packet read on page 3 at Fit Width goes into full screen and
/// out with the window's size and title bar reaching prev in every order
/// macOS may give them, all at once or through the zoom animation's sizes,
/// with the pages' renders finishing late or along the way. In every frame
/// drawn, page 3 is under the middle of the view, at the place it was,
/// sharp or standing in for itself; and nothing around the pages moves
/// once the window has its size.
fn check_letter_fullscreen(order: &str, renders: bool) {
    let film = film_letter(order, renders, false);
    let what = format!("{order}, renders along the way {renders}");
    check_pages(&film, &what);
    check_chrome(&film, &what);
}

#[test]
fn fullscreen_shows_page_together() {
    check_letter_fullscreen("together", false);
}

#[test]
fn fullscreen_shows_page_size_first() {
    check_letter_fullscreen("size first", false);
}

#[test]
fn fullscreen_shows_page_strip_first() {
    check_letter_fullscreen("strip first", false);
}

#[test]
fn fullscreen_shows_page_ramp_strip_at_start() {
    check_letter_fullscreen("ramp, strip at start", false);
}

#[test]
fn fullscreen_shows_page_ramp_strip_at_end_with_renders() {
    check_letter_fullscreen("ramp, strip at end", true);
}

#[test]
fn fullscreen_shows_page_size_first_with_renders() {
    check_letter_fullscreen("size first", true);
}

fn check_sidebar_fullscreen(order: &str) {
    let film = film_letter(order, false, true);
    check_chrome(&film, order);
    check_pages(&film, order);
}

#[test]
fn page_sidebar_stays_in_place_fullscreen_together() {
    check_sidebar_fullscreen("together");
}

#[test]
fn page_sidebar_stays_in_place_fullscreen_size_first() {
    check_sidebar_fullscreen("size first");
}

#[test]
fn page_sidebar_stays_in_place_fullscreen_strip_first() {
    check_sidebar_fullscreen("strip first");
}

const A4: (f32, f32) = (595.0, 842.0);
const LANDSCAPE: (f32, f32) = (792.0, 612.0);
const MIXED_PACKET: [(f32, f32); 10] = [
    LETTER, LETTER, LETTER, LETTER, A4, LETTER, LANDSCAPE, LETTER, LETTER, LETTER,
];
const LANDSCAPE_PACKET: [(f32, f32); 6] = [LETTER, LETTER, LETTER, LANDSCAPE, LETTER, LETTER];

fn check_mixed_or_zoomed_fullscreen(
    case: &str,
    sizes: &[(f32, f32)],
    page: usize,
    zoom: Option<prev::pdf::viewer::Zoom>,
    x: f32,
    order: &str,
) {
    let what = format!("{case}, {order}");
    let mut film = Film::open(&format!("{case}-{order}").replace([' ', ','], ""), sizes);
    film.settle = 2;
    if let Some(zoom) = zoom {
        film.app.tell_pdf(PdfMessage::Zoom(zoom));
    }
    film.app.tell_pdf(PdfMessage::GoTo {
        page,
        point: Some(Point::new(x, 150.0)),
    });
    film.release("read");
    assert!(
        film.app.pdf().place_to_keep().is_some(),
        "{what}: the place may not be kept"
    );
    if zoom.is_some() {
        assert!(film.app.offset().x > 0.0, "{what}: not scrolled sideways");
    }
    film.into_and_out(order, false);
    check_pages(&film, &what);
    assert_eq!(film.shots[film.start].page, Some(page), "{what}");
}

#[test]
fn mixed_a4_and_landscape_keeps_page_fullscreen_together() {
    check_mixed_or_zoomed_fullscreen(
        "an A4 and a landscape page among Letter pages",
        &MIXED_PACKET,
        5,
        None,
        0.0,
        "together",
    );
}

#[test]
fn mixed_a4_and_landscape_keeps_page_fullscreen_size_first() {
    check_mixed_or_zoomed_fullscreen(
        "an A4 and a landscape page among Letter pages",
        &MIXED_PACKET,
        5,
        None,
        0.0,
        "size first",
    );
}

#[test]
fn mixed_a4_and_landscape_keeps_page_fullscreen_strip_first() {
    check_mixed_or_zoomed_fullscreen(
        "an A4 and a landscape page among Letter pages",
        &MIXED_PACKET,
        5,
        None,
        0.0,
        "strip first",
    );
}

#[test]
fn landscape_among_portrait_keeps_page_fullscreen_together() {
    check_mixed_or_zoomed_fullscreen(
        "a landscape page among portrait ones",
        &LANDSCAPE_PACKET,
        2,
        None,
        0.0,
        "together",
    );
}

#[test]
fn landscape_among_portrait_keeps_page_fullscreen_size_first() {
    check_mixed_or_zoomed_fullscreen(
        "a landscape page among portrait ones",
        &LANDSCAPE_PACKET,
        2,
        None,
        0.0,
        "size first",
    );
}

#[test]
fn landscape_among_portrait_keeps_page_fullscreen_strip_first() {
    check_mixed_or_zoomed_fullscreen(
        "a landscape page among portrait ones",
        &LANDSCAPE_PACKET,
        2,
        None,
        0.0,
        "strip first",
    );
}

#[test]
fn zoomed_300_sideways_keeps_page_fullscreen_together() {
    check_mixed_or_zoomed_fullscreen(
        "Letter pages at 300% scrolled sideways",
        &[LETTER; 6],
        2,
        Some(prev::pdf::viewer::Zoom::To(3.0)),
        150.0,
        "together",
    );
}

#[test]
fn zoomed_300_sideways_keeps_page_fullscreen_size_first() {
    check_mixed_or_zoomed_fullscreen(
        "Letter pages at 300% scrolled sideways",
        &[LETTER; 6],
        2,
        Some(prev::pdf::viewer::Zoom::To(3.0)),
        150.0,
        "size first",
    );
}

#[test]
fn zoomed_300_sideways_keeps_page_fullscreen_strip_first() {
    check_mixed_or_zoomed_fullscreen(
        "Letter pages at 300% scrolled sideways",
        &[LETTER; 6],
        2,
        Some(prev::pdf::viewer::Zoom::To(3.0)),
        150.0,
        "strip first",
    );
}

#[test]
#[ignore = "prints every frame; run by hand with PREV_FRAMES set"]
fn print_letter_frames() {
    let only = std::env::var("PREV_ORDER").ok();
    if std::env::var_os("PREV_FLOATING").is_some() {
        ui::component::set_floating_bars(true);
    }
    for order in ORDERS {
        if only.as_deref().is_some_and(|only| !order.starts_with(only)) {
            continue;
        }
        for renders in [false, true] {
            for sidebar in [false, true] {
                if std::env::var_os("PREV_SIDEBAR").is_some() && !sidebar {
                    continue;
                }
                let film = film_letter(order, renders, sidebar);
                println!(
                    "== {order}, renders {renders}, sidebar {sidebar}\n{}",
                    film.table()
                );
            }
        }
    }
}
