//! Wish #145. The user, 8 Dec: "this space is still failing see how there isnt
//! equal space on both sides. please make sure all versions and everything
//! is equally spaced i am sick of this constantly happening".
//!
//! Measured on drawn 2× pixels in every top bar that shows a file name: the
//! clear space from the last control before the name to the name, from the
//! name to Search, and from Search to the first control after it are equal,
//! ink to ink. Photo and SVG have no Search: the space before the name equals
//! the space after it. The Start screen has the Cove mark where the name sits.
//! The name's hover plate has equal paddings: left equals right around the
//! ink, and top (to the name's cap top) equals bottom (from the second line's
//! baseline).
use super::*;

/// Equal within this much, ink to ink.
const SPACE_TOLERANCE: f32 = 2.;
const PLATE_TOLERANCE: f32 = 1.;
/// The right edge of the green window button (AppKit: origin 65, diameter
/// 14). The window buttons are native, so the test renders do not draw them.
const WINDOW_BUTTONS_INK: f32 = 79.;
/// A run of clear paper this wide ends a group (a name, a Search field).
const GROUP_BREAK: u32 = 14;
const BAR: f32 = 54.;
/// The name and the line under it, in every format's window bar.
const NAME_SIZE: f32 = 15.;
const SECOND_SIZE: f32 = 12.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Format {
    Pdf,
    Markdown,
    Photo,
    Svg,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Pdf => ".pdf",
            Self::Markdown => ".md",
            Self::Photo => ".png",
            Self::Svg => ".svg",
        }
    }

    fn has_search(self) -> bool {
        matches!(self, Self::Pdf | Self::Markdown)
    }
}

const WIDTHS: [f32; 7] = [420., 760., 1000., 1312., 1512., 1728., 1920.];
const STEMS: [&str; 3] = [
    "Draft",
    "Field Trial",
    "David L. Nelson, Michael M. Cox, Aaron A. Hoskins - Lehninger Principles of Biochemistry, Eighth Edition",
];

fn open(format: Format, stem: &str) -> App {
    load_ui_fonts();
    let name = format!("{stem}{}", format.extension());
    match format {
        Format::Pdf => named_fixture(1000., &name),
        Format::Markdown => {
            App::open_with(&name, |path| std::fs::write(path, SAMPLE_MD).unwrap(), held)
        }
        Format::Photo => App::open_with(
            &name,
            |path| {
                ::image::RgbaImage::from_pixel(320, 240, ::image::Rgba([220, 140, 110, 255]))
                    .save(path)
                    .unwrap()
            },
            held,
        ),
        Format::Svg => App::open_with(
            &name,
            |path| std::fs::write(path, SAMPLE_SVG).unwrap(),
            held,
        ),
    }
}

fn size(app: &mut App, width: f32, fullscreen: bool) {
    let title = if fullscreen { 0. } else { TITLE_BAR };
    // The bar follows the window size at once; pages may still be drawing.
    app.frame(title, Size::new(width, 240.), fullscreen);
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
}

struct Shot {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
    /// Columns inside an active tool's tile. Spaces count a tool's symbol,
    /// not the tile that shows it is on, so the bar never moves when a tool
    /// turns on; there only the symbol is ink.
    tile: Vec<bool>,
    tile_body: [u8; 3],
}

impl Shot {
    fn take(app: &mut App, dark: bool) -> Self {
        let theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
        let fill = ui::reading::tool_sel_fill(&theme);
        let (w, h, rgba) = render_app_rgba(app, theme);
        let mut shot = Self {
            w,
            h,
            rgba,
            tile: Vec::new(),
            tile_body: [0; 3],
        };
        let paper = shot.px(w / 2, 6).map(f32::from);
        let over = |c: usize, f: f32| (paper[c] * (1. - fill.a) + f * 255. * fill.a).round() as u8;
        shot.tile_body = [over(0, fill.r), over(1, fill.g), over(2, fill.b)];
        // A tile's body: a tall run of its exact colour. Its antialiased
        // edges reach a few pixels further.
        let body: Vec<bool> = (0..w)
            .map(|x| {
                band()
                    .filter(|&y| !Self::differs(shot.px(x, y), shot.tile_body, 2))
                    .count()
                    >= 40
            })
            .collect();
        shot.tile = (0..w as usize)
            .map(|x| (x.saturating_sub(3)..(x + 4).min(w as usize)).any(|i| body[i]))
            .collect();
        shot
    }

    fn px(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]]
    }

    fn differs(a: [u8; 3], b: [u8; 3], by: u8) -> bool {
        (0..3).any(|c| a[c].abs_diff(b[c]) >= by)
    }

    /// The bar's own paper in this column, above every control.
    fn paper(&self, x: u32) -> [u8; 3] {
        self.px(x, 6)
    }

    /// Anything drawn in column `x` between rows `y0..y1` (2× pixels); in an
    /// active tile, only its symbol.
    fn inked(&self, x: u32, rows: std::ops::Range<u32>) -> bool {
        let paper = self.paper(x);
        let tile = self.tile[x as usize];
        rows.into_iter().any(|y| {
            let p = self.px(x, y);
            if tile {
                Self::differs(p, paper, 24) && Self::differs(p, self.tile_body, 24)
            } else {
                Self::differs(p, paper, 6)
            }
        })
    }

    fn save(&self, path: &Path, height: f32) {
        let h = ((height * 2.) as u32).min(self.h);
        let crop = ::image::RgbaImage::from_fn(self.w, h, |x, y| {
            let i = ((y * self.w + x) * 4) as usize;
            ::image::Rgba([self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], 255])
        });
        crop.save(path).unwrap();
    }
}

/// The controls' rows: the bar less its top and bottom edges.
fn band() -> std::ops::Range<u32> {
    20..88
}

/// The x range of one character as laid out, from the glyph run.
fn glyph_span(content: &str, size: f32, font: iced::Font, index: usize) -> (f32, f32) {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self as layout, Paragraph as _};
    let paragraph = Paragraph::with_text(layout::Text {
        content,
        bounds: Size::INFINITE,
        size: iced::Pixels(size),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: layout::Shaping::Advanced,
        wrapping: layout::Wrapping::None,
    });
    let byte = content.char_indices().nth(index).unwrap().0;
    for run in paragraph.buffer().layout_runs() {
        for glyph in run.glyphs {
            if glyph.start == byte {
                return (glyph.x, glyph.x + glyph.w);
            }
        }
    }
    panic!("no glyph {index} in {content:?}")
}

#[derive(Debug, Clone, Copy)]
struct Heading {
    name: Rectangle,
    /// The line under the name; a very narrow Photo bar drops it.
    second: Option<Rectangle>,
}

impl Heading {
    fn bottom(&self) -> f32 {
        self.second.unwrap_or(self.name).y + self.second.unwrap_or(self.name).height
    }
}

/// The shown name (it may be shortened) and the line under it.
fn heading(app: &mut App, stem: &str, ext: &str) -> (Heading, String, String) {
    let labels = laid_out_labels(app);
    let first = stem.chars().next().unwrap();
    let (shown, name) = labels
        .iter()
        .find(|(text, b)| {
            b.y < BAR && text.starts_with(first) && text.ends_with(ext) && b.height < 26.
        })
        .cloned()
        .unwrap_or_else(|| panic!("{stem}{ext} is not on the bar: {labels:?}"));
    let second = labels.iter().find(|(text, b)| {
        b.y > name.y + 8. && b.y < BAR && (b.x - name.x).abs() < 3. && !text.trim().is_empty()
    });
    (
        Heading {
            name,
            second: second.map(|(_, b)| *b),
        },
        shown,
        second.map(|(t, _)| t.clone()).unwrap_or_default(),
    )
}

#[derive(Debug, Clone, Copy)]
struct Spaces {
    ink: (f32, f32),
    spaces: [Option<f32>; 3],
}

/// Ink to ink, in points, around the name (and Search).
fn spaces(shot: &Shot, h: Heading, search: bool) -> Spaces {
    let rows = (h.name.y * 2.) as u32..(h.bottom() * 2.).ceil() as u32;
    // The name's ink, and what is drawn under it, as one group.
    let mut x = ((h.name.x - 3.) * 2.) as u32;
    while !shot.inked(x, rows.clone()) {
        x += 1;
    }
    let left = x;
    let mut last = x;
    while x < shot.w && x - last <= GROUP_BREAK {
        if shot.inked(x, rows.clone()) {
            last = x;
        }
        x += 1;
    }
    let right = last + 1;
    let before = (0..left)
        .rev()
        .find(|&x| shot.inked(x, band()))
        .map_or(WINDOW_BUTTONS_INK, |x| (x + 1) as f32 / 2.);
    let next = |from: u32| (from..shot.w).find(|&x| shot.inked(x, band()));
    let after_name = next(right);
    let mut out = Spaces {
        ink: (left as f32 / 2., right as f32 / 2.),
        spaces: [Some(left as f32 / 2. - before), None, None],
    };
    let Some(start) = after_name else {
        return out;
    };
    out.spaces[1] = Some((start - right) as f32 / 2.);
    if search {
        // Search ends at the last ink before a run of clear paper.
        let mut x = start;
        let mut last = start;
        while x < shot.w && x - last <= GROUP_BREAK {
            if shot.inked(x, band()) {
                last = x;
            }
            x += 1;
        }
        let end = last + 1;
        out.spaces[2] = next(end).map(|n| (n - end) as f32 / 2.);
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct Plate {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

/// The hovered plate's paddings around the heading's ink: horizontally
/// from the outermost ink of both lines, vertically from the name's cap top
/// and the second line's baseline.
fn plate(shot: &Shot, h: Heading, ink: (f32, f32), shown: &str, second: &str) -> Plate {
    let (left, right) = ((ink.0 * 2.) as u32, (ink.1 * 2.) as u32);
    let second_box = h.second.expect("a line under the name");
    let mid_y = ((h.name.y + h.bottom()) / 2. * 2.) as u32;
    let paper = |x: u32| shot.paper(x);
    let same = |x: u32, y: u32| !Shot::differs(shot.px(x, y), paper(x), 3);
    let plate_left = (0..left).rev().find(|&x| same(x, mid_y)).unwrap() + 1;
    let plate_right = (right..shot.w).find(|&x| same(x, mid_y)).unwrap();
    // A flat-topped capital in the name, and a flat-bottomed character in
    // the line under it.
    let font = ui::reading::name_font();
    let (cap_index, _) = shown
        .chars()
        .enumerate()
        .find(|(_, c)| "BDEFHIKLMNPRTZ".contains(*c))
        .expect("a flat-topped capital in the name");
    let (a, b) = glyph_span(shown, NAME_SIZE, font, cap_index);
    let cols = ((h.name.x + a + 0.5) * 2.) as u32..((h.name.x + b - 0.5) * 2.) as u32;
    let name_rows = (h.name.y * 2.) as u32..((h.name.y + h.name.height) * 2.) as u32;
    let cap_top = name_rows
        .clone()
        .find(|&y| {
            cols.clone()
                .any(|x| Shot::differs(shot.px(x, y), shot.px(x, name_rows.start), 24))
        })
        .expect("cap top");
    let (base_index, _) = second
        .chars()
        .enumerate()
        .find(|(_, c)| "1247EFHIKLMNPRTZhiklmnr".contains(*c))
        .expect("a flat-bottomed character under the name");
    let (a, b) = glyph_span(second, SECOND_SIZE, ui::font::TEXT, base_index);
    let cols = ((second_box.x + a + 0.5) * 2.) as u32..((second_box.x + b - 0.5) * 2.) as u32;
    let second_rows = (second_box.y * 2.) as u32..((second_box.y + second_box.height) * 2.) as u32;
    let reference = second_rows.end;
    let baseline = second_rows
        .clone()
        .rev()
        .find(|&y| {
            cols.clone()
                .any(|x| Shot::differs(shot.px(x, y), shot.px(x, reference), 24))
        })
        .expect("baseline")
        + 1;
    let centre = (left + right) / 2;
    let plate_top = (0..cap_top).rev().find(|&y| same(centre, y)).unwrap() + 1;
    let plate_bottom = (baseline..shot.h).find(|&y| same(centre, y)).unwrap();
    Plate {
        left: (left - plate_left) as f32 / 2.,
        right: (plate_right - right) as f32 / 2.,
        top: (cap_top - plate_top) as f32 / 2.,
        bottom: (plate_bottom - baseline) as f32 / 2.,
    }
}

fn evidence() -> Option<PathBuf> {
    std::env::var_os("COVE_SPACING_EVIDENCE").map(PathBuf::from)
}

/// The plate's padding beside the ink and above the cap top / below the
/// baseline, the same in every format.
const PLATE: (f32, f32) = (6., 7.);

#[test]
fn ui_invariant_every_bar_spaces_name_and_search_evenly() {
    check(&[Format::Pdf], false, "pdf");
}

#[test]
fn ui_invariant_every_bar_spaces_name_and_search_evenly_in_markdown_and_start() {
    check(&[Format::Markdown], true, "markdown and start");
}

#[test]
fn ui_invariant_every_bar_spaces_name_and_search_evenly_in_photo_and_svg() {
    check(&[Format::Photo, Format::Svg], false, "photo and svg");
}

/// The three groups run in parallel.
fn check(formats: &[Format], start_screen: bool, part: &str) {
    use pdf_window::Message as P;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let out = evidence();
    if let Some(out) = &out {
        std::fs::create_dir_all(out).unwrap();
    }
    let mut failures = Vec::new();
    let mut table = String::new();
    for &format in formats {
        for stem in STEMS {
            for fullscreen in [false, true] {
                let mut app = open(format, stem);
                finish(&mut app);
                let markup_states: &[bool] = if format == Format::Pdf {
                    &[false, true]
                } else {
                    &[false]
                };
                for &markup in markup_states {
                    if markup {
                        let doc = app.doc();
                        app.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
                        app.settle(vec![]);
                    }
                    for width in WIDTHS {
                        size(&mut app, width, fullscreen);
                        let (h, shown, second) = heading(&mut app, stem, format.extension());
                        // Layout does not depend on the theme: the open markup row is
                        // checked in light only.
                        let themes: &[bool] = if markup { &[false] } else { &[false, true] };
                        for &dark in themes {
                            let shot = Shot::take(&mut app, dark);
                            let found = spaces(&shot, h, format.has_search());
                            let mode = if fullscreen { "full screen" } else { "window" };
                            let theme = if dark { "dark" } else { "light" };
                            let markup_note = if markup { " markup" } else { "" };
                            let at = format!(
                                "{format:?} {mode} {width} {theme} {}{markup_note}",
                                &stem[..stem.len().min(11)]
                            );
                            let shown_spaces: Vec<String> = found
                                .spaces
                                .iter()
                                .map(|s| s.map_or("-".into(), |s| format!("{s:.1}")))
                                .collect();
                            table.push_str(&format!(
                                "SPACES | {at} | {}\n",
                                shown_spaces.join(" | ")
                            ));
                            let measured: Vec<f32> =
                                found.spaces.iter().flatten().copied().collect();
                            let expected = if format.has_search() { 3 } else { 2 };
                            if measured.len() != expected {
                                failures.push(format!("{at}: found {shown_spaces:?}"));
                            } else {
                                let low = measured.iter().copied().fold(f32::INFINITY, f32::min);
                                let high = measured.iter().copied().fold(0., f32::max);
                                if high - low > SPACE_TOLERANCE {
                                    failures.push(format!("{at}: spaces {shown_spaces:?}"));
                                }
                            }
                            if let Some(out) = &out
                                && !dark
                                && !markup
                                && (width == 1000. || width == 1920.)
                                && stem == STEMS[1]
                            {
                                let mode = if fullscreen { "full-screen" } else { "window" };
                                shot.save(
                                    &out.join(format!("{format:?} {mode} {width} bar.png")),
                                    BAR,
                                );
                            }
                            // One hovered plate per format, mode and theme.
                            if width == 1000. && stem == STEMS[1] && !markup {
                                let at_name =
                                    iced::Point::new(h.name.center_x(), h.name.center_y());
                                app.pointer = mouse::Cursor::Available(at_name);
                                app.settle(vec![Event::Mouse(mouse::Event::CursorMoved {
                                    position: at_name,
                                })]);
                                let _ = Shot::take(&mut app, dark);
                                let hovered = Shot::take(&mut app, dark);
                                app.pointer = mouse::Cursor::Unavailable;
                                app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
                                let p = plate(&hovered, h, found.ink, &shown, &second);
                                table.push_str(&format!(
                                    "PLATE | {at} | {:.1} | {:.1} | {:.1} | {:.1}\n",
                                    p.left, p.right, p.top, p.bottom
                                ));
                                if (p.left - p.right).abs() > PLATE_TOLERANCE
                                    || (p.top - p.bottom).abs() > PLATE_TOLERANCE
                                {
                                    failures.push(format!("{at}: plate {p:?}"));
                                }
                                // The same plate in every format.
                                if (p.left - PLATE.0).abs() > PLATE_TOLERANCE
                                    || (p.top - PLATE.1).abs() > PLATE_TOLERANCE
                                {
                                    failures.push(format!("{at}: plate {p:?} is not {PLATE:?}"));
                                }
                                if let Some(out) = &out
                                    && !dark
                                {
                                    let mode = if fullscreen { "full-screen" } else { "window" };
                                    hovered.save(
                                        &out.join(format!(
                                            "{format:?} {mode} {width} name plate.png"
                                        )),
                                        BAR,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // The Start screen: the Cove mark sits where a name would, then Search,
    // then the view and Settings controls. The space from the mark to Search
    // equals the space from Search to the controls.
    for fullscreen in [false, true].into_iter().filter(|_| start_screen) {
        for width in WIDTHS.into_iter().filter(|&w| w >= 760.) {
            let mut start = start_app(width, true);
            let title = if fullscreen { 0. } else { TITLE_BAR };
            start.frame(title, Size::new(width, 700.), fullscreen);
            let labels = laid_out_labels(&mut start);
            let (_, mark) = labels
                .iter()
                .find(|(text, b)| text == "Cove" && b.y < BAR)
                .cloned()
                .expect("the Cove mark");
            for dark in [false, true] {
                let shot = Shot::take(&mut start, dark);
                let rows = (mark.y * 2.) as u32..((mark.y + mark.height) * 2.) as u32;
                let mut x = (mark.x * 2.) as u32;
                let mut last = x;
                while x - last <= GROUP_BREAK {
                    if shot.inked(x, rows.clone()) {
                        last = x;
                    }
                    x += 1;
                }
                let mark_end = last + 1;
                let next = |from: u32| (from..shot.w).find(|&x| shot.inked(x, band()));
                let search = next(mark_end).expect("Search");
                let mut x = search;
                let mut last = search;
                while x - last <= GROUP_BREAK {
                    if shot.inked(x, band()) {
                        last = x;
                    }
                    x += 1;
                }
                let search_end = last + 1;
                let controls = next(search_end).expect("the Start controls");
                let before = (search - mark_end) as f32 / 2.;
                let after = (controls - search_end) as f32 / 2.;
                let mode = if fullscreen { "full screen" } else { "window" };
                let theme = if dark { "dark" } else { "light" };
                let at = format!("Start {mode} {width} {theme} Cove");
                table.push_str(&format!("SPACES | {at} | {before:.1} | {after:.1} | -\n"));
                if (before - after).abs() > SPACE_TOLERANCE {
                    failures.push(format!("{at}: spaces {before:.1} / {after:.1}"));
                }
                if let Some(out) = &out
                    && !dark
                    && (width == 1000. || width == 1920.)
                {
                    let mode = if fullscreen { "full-screen" } else { "window" };
                    shot.save(&out.join(format!("Start {mode} {width} bar.png")), BAR);
                }
            }
        }
    }
    println!("{table}");
    if let Some(out) = &out {
        std::fs::write(out.join(format!("measurements ({part}).txt")), &table).unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} uneven bars:\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}
