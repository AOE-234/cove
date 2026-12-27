//! Optical top-bar spacing, name hover plate padding, wide zoom-pair
//! positioning, and full-filename reveal tooltips across every format.
use super::*;

const SPACE_TOLERANCE: f32 = 2.;
const PLATE_TOLERANCE: f32 = 1.;
const WINDOW_BUTTONS_INK: f32 = 79.;
const GROUP_BREAK: u32 = 14;
const BAR: f32 = 54.;
const NAME_SIZE: f32 = 15.;
const PLATE: (f32, f32) = (5., 4.);
const PLATE_BELOW_BASELINE: f32 = 6.;
const CHEVRON_SPACE: f32 = 16.;
const WIDTHS: [f32; 7] = [420., 760., 1000., 1312., 1512., 1728., 1920.];
const STEMS: [&str; 3] = [
    "Draft",
    "Field Trial",
    "Daniel P. Whitby, Marion T. Ashe, Harold A. Quill - Thorne Principles of Coastal Geology, Eighth Edition",
];
pub(super) const TEXTBOOK: &str = "Architecture (Reginald H. Holloway, Edward M. Winslow)";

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
}

fn open(format: Format, stem: &str) -> App {
    load_ui_fonts();
    let name = format!("{stem}{}", format.extension());
    match format {
        Format::Pdf => named_fixture(1000., &name),
        Format::Markdown => App::open_with(&name, |p| std::fs::write(p, SAMPLE_MD).unwrap(), held),
        Format::Photo => App::open_with(
            &name,
            |p| {
                ImageFixture::rgba(p, 320, 240, [220, 140, 110, 255]);
            },
            held,
        ),
        Format::Svg => App::open_with(&name, |p| std::fs::write(p, SAMPLE_SVG).unwrap(), held),
    }
}

fn size(app: &mut App, width: f32, fullscreen: bool) {
    app.frame(
        if fullscreen { 0. } else { TITLE_BAR },
        Size::new(width, 240.),
        fullscreen,
    );
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
}

fn band() -> std::ops::Range<u32> {
    20..88
}

struct Shot {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
    tile: Vec<bool>,
    tile_body: [u8; 3],
}

impl Shot {
    fn take(app: &mut App, dark: bool) -> Self {
        let theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
        let fill = ui::reading::tool_sel_fill(&theme);
        let (w, h, rgba) = render_top_rgba(app, theme, BAR);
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
    fn paper(&self, x: u32) -> [u8; 3] {
        self.px(x, 6)
    }
    fn inked(&self, x: u32, rows: std::ops::Range<u32>) -> bool {
        let (paper, tile) = (self.paper(x), self.tile[x as usize]);
        rows.into_iter().any(|y| {
            let p = self.px(x, y);
            if tile {
                Self::differs(p, paper, 24) && Self::differs(p, self.tile_body, 24)
            } else {
                Self::differs(p, paper, 6)
            }
        })
    }
    fn span_end(&self, start: u32, rows: std::ops::Range<u32>) -> u32 {
        let (mut x, mut last) = (start, start);
        while x < self.w && x - last <= GROUP_BREAK {
            if self.inked(x, rows.clone()) {
                last = x;
            }
            x += 1;
        }
        last + 1
    }
    fn next_ink(&self, from: u32) -> Option<u32> {
        (from..self.w).find(|&x| self.inked(x, band()))
    }
}

fn gap_range(gaps: &[f32]) -> (f32, f32) {
    gaps.iter()
        .copied()
        .fold((f32::INFINITY, 0.0_f32), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        })
}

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
        for g in run.glyphs {
            if g.start == byte {
                return (g.x, g.x + g.w);
            }
        }
    }
    panic!("no glyph {index} in {content:?}")
}

#[derive(Debug, Clone, Copy)]
struct Heading {
    name: Rectangle,
    second: Option<Rectangle>,
}
impl Heading {
    fn bottom(&self) -> f32 {
        let r = self.second.unwrap_or(self.name);
        r.y + r.height
    }
}

fn heading(app: &mut App, stem: &str, ext: &str) -> (Heading, String) {
    let labels = laid_out_labels(app);
    let first = stem.chars().next().unwrap();
    let (shown, name) = labels
        .iter()
        .find(|(t, b)| b.y < BAR && t.starts_with(first) && t.ends_with(ext) && b.height < 26.)
        .cloned()
        .unwrap_or_else(|| panic!("{stem}{ext} not on bar"));
    let second = labels
        .iter()
        .find(|(t, b)| {
            b.y > name.y + 8. && b.y < BAR && (b.x - name.x).abs() < 3. && !t.trim().is_empty()
        })
        .map(|(_, b)| *b);
    (Heading { name, second }, shown)
}

#[derive(Debug, Clone, Copy)]
struct Spaces {
    ink: (f32, f32),
    spaces: [Option<f32>; 3],
}

/// Where the bar's first ink would be with nothing drawn before the name:
/// the window buttons in a window. Full screen has none, so the space
/// before the name is measured from the screen's edge.
fn leading_ink(fullscreen: bool) -> f32 {
    if fullscreen { 0. } else { WINDOW_BUTTONS_INK }
}

fn spaces(shot: &Shot, h: Heading, fullscreen: bool) -> Spaces {
    let rows = (h.name.y * 2.) as u32..(h.bottom() * 2.).ceil() as u32;
    let mut left = ((h.name.x - 3.) * 2.) as u32;
    while !shot.inked(left, rows.clone()) {
        left += 1;
    }
    let right = shot.span_end(left, rows);
    let before = (0..left)
        .rev()
        .find(|&x| shot.inked(x, band()))
        .map_or(leading_ink(fullscreen), |x| (x + 1) as f32 / 2.);
    let mut out = Spaces {
        ink: (left as f32 / 2., right as f32 / 2.),
        spaces: [Some(left as f32 / 2. - before), None, None],
    };
    let Some(start) = shot.next_ink(right) else {
        return out;
    };
    out.spaces[1] = Some((start - right) as f32 / 2.);
    let end = shot.span_end(start, band());
    out.spaces[2] = shot.next_ink(end).map(|n| (n - end) as f32 / 2.);
    out
}

fn check_plate(
    shot: &Shot,
    original: &Shot,
    h: Heading,
    shown: &str,
    at: &str,
    failures: &mut Vec<String>,
) {
    let rows = (h.name.y * 2.) as u32..((h.name.y + h.name.height) * 2.) as u32;
    let name = ((h.name.x - 1.) * 2.) as u32..((h.name.x + h.name.width + 1.) * 2.) as u32;
    let mut ink = name.filter(|&x| original.inked(x, rows.clone()));
    let (left, right) = (ink.next().unwrap(), ink.next_back().unwrap() + 1);
    let mid_y = (h.name.center_y() * 2.) as u32;
    let same = |x: u32, y: u32| !Shot::differs(shot.px(x, y), shot.paper(x), 3);
    let plate_left = (0..left).rev().find(|&x| same(x, mid_y)).unwrap() + 1;
    let plate_right = (right..shot.w).find(|&x| same(x, mid_y)).unwrap();
    assert!(
        (right + 3..plate_right).any(|x| rows.clone().any(|y| Shot::differs(
            shot.px(x, y),
            shot.paper(x),
            55
        ))),
        "missing chevron"
    );
    let (cap_idx, _) = shown
        .chars()
        .enumerate()
        .find(|(_, c)| "BDEFHIKLMNPRTZ".contains(*c))
        .unwrap();
    let (a, b) = glyph_span(shown, NAME_SIZE, ui::reading::name_font(), cap_idx);
    let cols = ((h.name.x + a + 0.5) * 2.) as u32..((h.name.x + b - 0.5) * 2.) as u32;
    let row_start = rows.start;
    let row_ink = |y: u32| {
        cols.clone()
            .any(|x| Shot::differs(shot.px(x, y), shot.px(x, row_start), 24))
    };
    let (cap_top, baseline) = (
        rows.clone().find(|&y| row_ink(y)).unwrap(),
        rows.rev().find(|&y| row_ink(y)).unwrap() + 1,
    );
    let centre = (left + right) / 2;
    let (pt, pb) = (
        (0..cap_top).rev().find(|&y| same(centre, y)).unwrap() + 1,
        (baseline..shot.h).find(|&y| same(centre, y)).unwrap(),
    );
    let (pl, pr, ptop, pbot) = (
        (left - plate_left) as f32 / 2.,
        (plate_right - right) as f32 / 2. - CHEVRON_SPACE,
        (cap_top - pt) as f32 / 2.,
        (pb - baseline) as f32 / 2.,
    );
    if (pl - pr).abs() > PLATE_TOLERANCE
        || (pl - PLATE.0).abs() > PLATE_TOLERANCE
        || (ptop - PLATE.1).abs() > PLATE_TOLERANCE
        || (pbot - PLATE_BELOW_BASELINE).abs() > PLATE_TOLERANCE
    {
        failures.push(format!(
            "{at}: plate ({pl:.1},{pr:.1},{ptop:.1},{pbot:.1}) != {PLATE:?}"
        ));
    }
}

#[test]
fn ui_invariant_even_bar_spacing_pdf() {
    check(Format::Pdf);
}
#[test]
fn ui_invariant_even_bar_spacing_markdown() {
    check(Format::Markdown);
}
#[test]
fn ui_invariant_even_bar_spacing_photo() {
    check(Format::Photo);
}
#[test]
fn ui_invariant_even_bar_spacing_svg() {
    check(Format::Svg);
}

fn check_even(found: &Spaces, at: &str, failures: &mut Vec<String>) {
    let measured: Vec<f32> = found.spaces.iter().flatten().copied().collect();
    let (low, high) = gap_range(&measured);
    if measured.len() != 3 || high - low > SPACE_TOLERANCE {
        failures.push(format!("{at}: {measured:?}"));
    }
}

/// `check_zoom_pair` measures the plain bar at more widths than these.
fn check(format: Format) {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    for stem in STEMS {
        if format != Format::Pdf && stem != STEMS[1] {
            continue;
        }
        for fullscreen in [false, true] {
            let mut app = open(format, stem);
            finish(&mut app);
            for &markup in if format == Format::Pdf {
                &[false, true][..]
            } else {
                &[false][..]
            } {
                if markup {
                    app.send_pdf(P::ToggleMarkupBar);
                }
                for width in WIDTHS {
                    if !markup && !(width == 1000. && stem == STEMS[1]) {
                        continue;
                    }
                    size(&mut app, width, fullscreen);
                    let (h, shown) = heading(&mut app, stem, format.extension());
                    for &dark in if markup {
                        &[false][..]
                    } else {
                        &[false, true][..]
                    } {
                        let shot = Shot::take(&mut app, dark);
                        let found = spaces(&shot, h, fullscreen);
                        let at = format!(
                            "{format:?} fs={fullscreen} {width} dark={dark} markup={markup} {}",
                            &stem[..stem.len().min(11)]
                        );
                        check_even(&found, &at, &mut failures);
                        if !markup {
                            move_pointer(&mut app, h.name.center());
                            let _ = Shot::take(&mut app, dark);
                            let hovered = Shot::take(&mut app, dark);
                            app.pointer = mouse::Cursor::Unavailable;
                            app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
                            check_plate(&hovered, &shot, h, &shown, &at, &mut failures);
                        }
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "uneven bars:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_even_bar_spacing_start() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    for fullscreen in [false, true] {
        for width in WIDTHS.into_iter().filter(|&w| w >= 760.) {
            let mut start = start_app(width, true);
            start.frame(
                if fullscreen { 0. } else { TITLE_BAR },
                Size::new(width, 240.),
                fullscreen,
            );
            let mark = laid_out_labels(&mut start)
                .into_iter()
                .find(|(t, b)| t == "Cove" && b.y < BAR)
                .unwrap()
                .1;
            for dark in [false, true] {
                let shot = Shot::take(&mut start, dark);
                let mark_end = shot.span_end(
                    (mark.x * 2.) as u32,
                    (mark.y * 2.) as u32..((mark.y + mark.height) * 2.) as u32,
                );
                let search = shot.next_ink(mark_end).unwrap();
                let search_end = shot.span_end(search, band());
                let controls = shot.next_ink(search_end).unwrap();
                let (before, after) = (
                    (search - mark_end) as f32 / 2.,
                    (controls - search_end) as f32 / 2.,
                );
                if (before - after).abs() > SPACE_TOLERANCE {
                    failures.push(format!(
                        "Start fs={fullscreen} {width} dark={dark}: {before:.1}/{after:.1}"
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "uneven Start bars:\n  {}",
        failures.join("\n  ")
    );
}

mod zoom_pair {
    use super::*;

    const ZOOM_SPACE: f32 = 40.;
    const WIDTHS: [f32; 13] = [
        420., 640., 760., 860., 1000., 1050., 1100., 1200., 1312., 1440., 1512., 1728., 1920.,
    ];

    fn groups(shot: &Shot, from: u32, to: u32) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for x in from..to {
            if !shot.inked(x, band()) {
                continue;
            }
            match out.last_mut() {
                Some(last) if x - last.1 <= GROUP_BREAK => last.1 = x + 1,
                _ => out.push((x, x + 1)),
            }
        }
        out
    }

    fn rows(shot: &Shot, xs: (u32, u32)) -> (u32, u32) {
        let inked = |y: u32| (xs.0..xs.1).any(|x| shot.inked(x, y..y + 1));
        (
            band().find(|&y| inked(y)).unwrap(),
            band().rev().find(|&y| inked(y)).unwrap() + 1,
        )
    }

    fn zoom_before_name(
        app: &mut App,
        format: Format,
        before: &[(u32, u32)],
        at: &str,
        failures: &mut Vec<String>,
    ) -> bool {
        if format == Format::Markdown {
            let Some(&(a, b)) = before.last() else {
                return false;
            };
            return laid_out_labels(app).iter().any(|(t, r)| {
                t == "16" && r.y < BAR && r.x * 2. >= a as f32 && (r.x + r.width) * 2. <= b as f32
            });
        }
        let tools = if format == Format::Pdf { 3 } else { 0 };
        if before.len() == tools + 1 {
            let (l, r) = before[tools];
            if format != Format::Pdf
                || !matches!(
                    click_at(app, (l + r) as f32 / 4., 27.).as_slice(),
                    [P::ReadingAddNoteButton]
                )
            {
                failures.push(format!("{at}: half zoom pair {before:?}"));
            }
            app.pointer = mouse::Cursor::Unavailable;
        }
        before.len() >= tools + 2
    }

    #[test]
    fn ui_invariant_zoom_pair_before_name_pdf() {
        check_zoom_pair(Format::Pdf);
    }
    #[test]
    fn ui_invariant_zoom_pair_before_name_markdown() {
        check_zoom_pair(Format::Markdown);
    }
    #[test]
    fn ui_invariant_zoom_pair_before_name_photo() {
        check_zoom_pair(Format::Photo);
    }
    #[test]
    fn ui_invariant_zoom_pair_before_name_svg() {
        check_zoom_pair(Format::Svg);
    }

    /// Also holds the plain bar to even spacing, on the same pictures.
    fn check_zoom_pair(format: Format) {
        ui::motion::set_reduced(true);
        load_ui_fonts();
        let mut failures = Vec::new();
        for stem in STEMS {
            let mut app = open(format, stem);
            finish(&mut app);
            for fullscreen in [false, true] {
                let mut shown_from = None;
                for width in WIDTHS {
                    size(&mut app, width, fullscreen);
                    let (h, _) = heading(&mut app, stem, format.extension());
                    for dark in [false, true] {
                        let at = format!(
                            "{format:?} fs={fullscreen} {width} dark={dark} {}",
                            &stem[..stem.len().min(11)]
                        );
                        let shot = Shot::take(&mut app, dark);
                        let found = spaces(&shot, h, fullscreen);
                        check_even(&found, &at, &mut failures);
                        let before = groups(&shot, 0, (found.ink.0 * 2.) as u32);
                        let zoom = zoom_before_name(&mut app, format, &before, &at, &mut failures);
                        if format == Format::Pdf && app.pdf().wide_full_screen_bar() {
                            if before.len() != 13 || !zoom {
                                failures.push(format!("{at}: wide tools {before:?}"));
                            }
                            let more = groups(&shot, shot.w - 120, shot.w).pop().unwrap();
                            let middle = |g| (rows(&shot, g).0 + rows(&shot, g).1) as f32 / 4.;
                            for group in &before {
                                if (middle(*group) - middle(more)).abs() > 1. {
                                    failures.push(format!("{at}: {group:?} off the bar's middle"));
                                }
                            }
                            shown_from.get_or_insert(width);
                            continue;
                        }
                        if zoom {
                            shown_from.get_or_insert(width);
                        } else if let Some(first) = shown_from {
                            failures.push(format!("{at}: lost after {first}"));
                        }
                        if width <= 420. && zoom {
                            failures.push(format!("{at}: zoom on narrowest"));
                        }
                        if !zoom {
                            continue;
                        }
                        let needed = if format == Format::Markdown { 1 } else { 2 };
                        let start = if format == Format::Pdf {
                            3
                        } else {
                            before.len() - needed
                        };
                        let (first, last) = (before[start], before[start + needed - 1]);
                        let prev_x = if start > 0 {
                            before[start - 1].1 as f32 / 2.
                        } else {
                            leading_ink(fullscreen)
                        };
                        let mut measured = vec![first.0 as f32 / 2. - prev_x];
                        measured.extend(found.spaces.iter().flatten().copied());
                        let (low, high) = gap_range(&measured);
                        if measured.len() != 4
                            || high - low > SPACE_TOLERANCE
                            || low < ZOOM_SPACE - SPACE_TOLERANCE
                        {
                            failures.push(format!("{at}: spaces {measured:?}"));
                        }
                        if format != Format::Markdown
                            && !(14. ..=44.).contains(&((last.0 - first.1) as f32 / 2.))
                        {
                            failures.push(format!("{at}: pair gap"));
                        }
                        let more = groups(&shot, shot.w - 120, shot.w).pop().unwrap();
                        let mid = |r: (u32, u32)| (r.0 + r.1) as f32 / 4.;
                        let more_mid = mid(rows(&shot, more));
                        for g in [first, last] {
                            if (mid(rows(&shot, g)) - more_mid).abs() > 1. {
                                failures.push(format!("{at}: zoom vertical center"));
                            }
                        }
                    }
                }
                if !fullscreen && shown_from.is_none_or(|w| w > 1312.) {
                    failures.push(format!(
                        "{format:?} {stem}: no zoom by 1312 ({shown_from:?})"
                    ));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "zoom pair problems:\n  {}",
            failures.join("\n  ")
        );
    }

    #[test]
    fn ui_invariant_zoom_buttons_zoom_every_format() {
        ui::motion::set_reduced(true);
        load_ui_fonts();
        for format in [Format::Pdf, Format::Markdown, Format::Photo, Format::Svg] {
            let mut app = open(format, STEMS[1]);
            finish(&mut app);
            size(&mut app, 1440., false);
            finish(&mut app);
            let (h, _) = heading(&mut app, STEMS[1], format.extension());
            let shot = Shot::take(&mut app, false);
            let before = groups(&shot, 0, (spaces(&shot, h, false).ink.0 * 2.) as u32);
            let read = |a: &App| match format {
                Format::Pdf => a.viewer().layout.zoom,
                Format::Markdown => f32::from(a.prev.settings.markdown_text_size),
                Format::Photo | Format::Svg => match &a.window().active_tab().content {
                    Content::Document(Document {
                        images: Some(img), ..
                    }) => img.zoom(),
                    _ => panic!("image window"),
                },
            };
            let mid_y = h.name.y + 9.;
            let click = |a: &mut App, x: f32| {
                toolbar_click(a, iced::Point::new(x, mid_y));
                finish(a);
                a.pointer = mouse::Cursor::Unavailable;
            };
            let (minus, plus) = if format == Format::Markdown {
                let labels = laid_out_labels(&mut app);
                let find = |s: &str| {
                    labels
                        .iter()
                        .find(|(t, r)| t == s && r.y < BAR && r.x < h.name.x)
                        .unwrap()
                        .1
                        .center_x()
                };
                (find("−"), find("+"))
            } else {
                let start = match format {
                    Format::Pdf if app.pdf().wide_full_screen_bar() => 7,
                    Format::Pdf => 3,
                    _ => 0,
                };
                let [out, inn, ..] = &before[start..] else {
                    panic!("{format:?} missing zoom pair")
                };
                ((out.0 + out.1) as f32 / 4., (inn.0 + inn.1) as f32 / 4.)
            };
            if format != Format::Markdown {
                for (x, tip) in [(minus, "Zoom Out  ⌘−"), (plus, "Zoom In  ⌘+")] {
                    super::super::hover_until_tip(&mut app, iced::Point::new(x, mid_y));
                    assert!(
                        laid_out_labels(&mut app).iter().any(|(t, _)| t == tip),
                        "{format:?} missing {tip}"
                    );
                    app.pointer = mouse::Cursor::Unavailable;
                    app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
                }
            }
            let start = read(&app);
            click(&mut app, plus);
            let bigger = read(&app);
            assert!(bigger > start);
            click(&mut app, minus);
            click(&mut app, minus);
            assert!(read(&app) < bigger);
        }
    }
}

#[test]
fn ui_invariant_wave_b_wide_names_tools_and_full_filename_hover() {
    ui::motion::set_reduced(true);
    let mut failures = vec![];
    for format in [Format::Pdf, Format::Markdown, Format::Photo, Format::Svg] {
        let mut app = open(format, TEXTBOOK);
        finish(&mut app);
        let title = format!("{TEXTBOOK}{}", format.extension());
        for fullscreen in [false, true] {
            for width in [1280., 1400., 1440., 1600., 1728.] {
                size(&mut app, width, fullscreen);
                let (h, shown) = heading(&mut app, TEXTBOOK, format.extension());
                let at = format!("{format:?} {width} fs={fullscreen}");
                if format == Format::Pdf && !app.pdf().wide_full_screen_bar() {
                    failures.push(format!("{at} missing expanded tools"));
                }
                if width >= 1600. && shown != title {
                    failures.push(format!("{at} shortened"));
                }
                for dark in [false, true] {
                    let shot = Shot::take(&mut app, dark);
                    let gaps: Vec<f32> = spaces(&shot, h, fullscreen)
                        .spaces
                        .into_iter()
                        .flatten()
                        .collect();
                    let first = (0..shot.w).find(|&x| shot.inked(x, band())).unwrap() as f32 / 2.;
                    let (low, high) = gap_range(&gaps);
                    if !fullscreen && first < WINDOW_BUTTONS_INK + 8. {
                        failures.push(format!("{at} traffic lights"));
                    }
                    if high - low > SPACE_TOLERANCE || (format == Format::Pdf && high > 80.) {
                        failures.push(format!("{at} dark={dark} {gaps:?}"));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    for dark in [false, true] {
        let theme = cove_theme(dark);
        let stem = STEMS[2];
        for format in [Format::Pdf, Format::Markdown, Format::Photo, Format::Svg] {
            let mut app = open(format, stem);
            app.prev.theme = theme.clone();
            app.frame(TITLE_BAR, Size::new(840., 650.), false);
            finish(&mut app);
            let (h, shown) = heading(&mut app, stem, format.extension());
            assert!(shown.contains('…'));
            assert_reveal(
                &mut app,
                h.name.center(),
                &format!("{stem}{}", format.extension()),
                "title",
            );
        }
        let filename = format!("{stem}.pdf");
        let mut app = named_fixture(960., &filename);
        app.prev.theme = theme.clone();
        let doc = app.doc();
        paired_pdfs::add(&mut app, "Short rubric.pdf", &[(560, 720); 2]);
        let _ = premium_a::image_of(&mut app, &theme);
        let strip = app.window().strip.bounds.get().unwrap();
        let pill = app.window().strip.drawn(doc).unwrap();
        assert!(app.window().strip.drawn_name(doc).unwrap().contains('…'));
        assert_reveal(
            &mut app,
            iced::Point::new(strip.x + pill.center_x(), strip.y + pill.center_y()),
            &filename,
            "tab",
        );
        app.pointer = mouse::Cursor::Unavailable;
        app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
        app.shortcut(Action::ToggleSplitView);
        finish(&mut app);
        toolbar_click_label(&mut app, "+");
        let target = laid_out_labels(&mut app)
            .into_iter()
            .find(|(t, b)| t.starts_with('D') && t.contains('…') && b.y > 100.)
            .unwrap();
        assert_reveal(&mut app, target.1.center(), &filename, "split chooser");
    }

    let mut long = named_fixture(900., LONG_TITLE);
    let (h, shown) = heading(&mut long, STEMS[2], ".pdf");
    assert_ne!(shown, LONG_TITLE);
    long.send_pdf(P::ToggleNamePopover);
    assert!(long.pdf().name_popover_open());
    assert_no_reveal(
        &mut long,
        h.name.center(),
        LONG_TITLE,
        "open rename popover",
    );

    let mut short = named_fixture(900., "Coastal survey.pdf");
    let title = label_bounds(&mut short, "Coastal survey.pdf").unwrap();
    assert_no_reveal(
        &mut short,
        title.center(),
        "Coastal survey.pdf",
        "untruncated title",
    );
}

fn assert_no_reveal(app: &mut App, at: iced::Point, name: &str, surface: &str) {
    hover_until_tip(app, at);
    assert!(
        !laid_out_labels(app)
            .into_iter()
            .any(|(t, b)| t.ends_with(name) && b.y > at.y + 10.),
        "{surface} leaked tip"
    );
}

fn assert_reveal(app: &mut App, at: iced::Point, name: &str, surface: &str) {
    let theme = app.prev.theme.clone();
    hover_until_tip(app, at);
    let image = premium_a::image_of(app, &theme);
    let (_, b) = laid_out_labels(app)
        .into_iter()
        .find(|(t, b)| t.ends_with(name) && b.y > at.y)
        .expect(surface);
    assert!(
        b.x >= 0.
            && b.x + b.width <= app.size.width + 0.5
            && b.y + b.height <= app.size.height + 0.5
    );
    let (fill, _) = ui::style::tooltip_colors(&ui::Scheme::of(&theme));
    let card = premium_a::color_box(&image, premium_a::rgb(fill), b.expand(9.), 6).expect(surface);
    assert!(
        card.contains(b.center()) && card.width >= b.width - 1. && card.height >= b.height - 1.
    );
}
