//! Every pen colour and width, drawn as a quick loop with a tail at
//! whole-point pointer positions, reaches the reopened PDF and the exported
//! photo as it was drawn, and only in the intended one of two same-named files.
use super::*;
use image_window::Message as Image;
use prev::pdf::markup::smooth;
use prev::pdf::viewer::PdfViewer;

const PEN_COLORS: [[u8; 3]; 5] = [
    [0x00, 0x00, 0x00],
    [0x00, 0x7a, 0xff],
    [0x34, 0xc7, 0x59],
    [0xff, 0xcc, 0x00],
    prev_store::settings::GRADING_RED,
];
/// The slider's ends and the Fine, Medium and Bold presets.
const PEN_WIDTHS: [f32; 5] = [0.5, 1.0, 2.0, 4.0, 8.0];
/// Loop radius and straight tail of a handwritten mark, in screen points.
const RADIUS: f32 = 12.0;
const TAIL: f32 = 30.0;
/// How far ink may stray from the pointer's true path, in screen points,
/// for slow and quick strokes. Whole-point pointer positions alone account
/// for up to 0.71. The previous pen strayed 0.85 and 2.94 on the PDF.
const STRAY: [f32; 2] = [0.6, 2.25];

/// One drawn stroke, in page points: the loop's centre and radius, where
/// the tail ends, the page points the pen kept, and screen points per page point.
struct Drawn {
    centre: Point,
    radius: f32,
    tail_end: f32,
    samples: Vec<Point>,
    zoom: f32,
    limit: f32,
}

impl Drawn {
    /// Distance from `p` to the loop or the tail, in screen points.
    fn stray(&self, p: Point) -> f32 {
        let circle = ((p.x - self.centre.x).hypot(p.y - self.centre.y) - self.radius).abs();
        let along = p.x.clamp(self.centre.x + self.radius, self.tail_end);
        let tail = (p.x - along).hypot(p.y - self.centre.y);
        circle.min(tail) * self.zoom
    }
}

/// A loop then a tail to the right, `step` screen points apart, as the
/// mouse reports them: rounded to whole points. `at` is in screen points
/// from the page's corner.
fn path(viewer: &PdfViewer, at: (f32, f32), quick: bool) -> (Vec<(f32, f32)>, Drawn) {
    let step = if quick { 8.0 } else { 2.0 };
    let layout = &viewer.layout;
    let (left, top) = layout.to_document(0, Point::new(0.0, 0.0)).unwrap();
    let (one, _) = layout.to_document(0, Point::new(1.0, 0.0)).unwrap();
    let zoom = one - left;
    let (cx, cy) = (left + at.0, top + at.1);
    let turns = (std::f32::consts::TAU * RADIUS / step).ceil() as usize;
    let mut screen: Vec<(f32, f32)> = (0..=turns)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / turns as f32;
            (cx + RADIUS * a.cos(), cy - RADIUS * a.sin())
        })
        .collect();
    let tail = (TAIL / step).ceil() as usize;
    screen.extend((1..=tail).map(|i| (cx + RADIUS + TAIL * i as f32 / tail as f32, cy)));
    let screen: Vec<_> = screen
        .into_iter()
        .map(|(x, y)| (x.round(), y.round()))
        .collect();
    // The pen keeps a position closer than 0.75 page points to the last
    // one it kept only until the next arrives.
    let mut samples: Vec<Point> = Vec::new();
    let mut provisional = false;
    for &(x, y) in &screen {
        let p = layout.to_page(0, x, y).unwrap();
        let Some(&last) = samples.last() else {
            samples.push(p);
            continue;
        };
        if last == p {
            continue;
        }
        if provisional {
            samples.pop();
        }
        let anchor = *samples.last().unwrap();
        provisional = (p.x - anchor.x).hypot(p.y - anchor.y) < 0.75;
        if p != anchor {
            samples.push(p);
        }
    }
    let centre = layout.to_page(0, cx, cy).unwrap();
    let drawn = Drawn {
        centre,
        radius: RADIUS / zoom,
        tail_end: centre.x + (RADIUS + TAIL) / zoom,
        samples,
        zoom,
        limit: STRAY[usize::from(quick)],
    };
    (screen, drawn)
}

/// A pen setting or a pointer event, for a PDF window or a photo's markup.
enum Input {
    Edit(EditMessage),
    View(PdfMessage),
}

/// Every colour and width, a slow stroke (2 screen points apart) for the
/// first colour and quick ones (8 apart) for the rest, on a 5 × 5 grid.
fn sweep(
    d: &mut Driver,
    viewer: impl Fn(&Driver) -> &PdfViewer,
    send: impl Fn(&mut Driver, Input),
) -> Vec<(Drawn, [u8; 3], f32)> {
    let mut drawn = Vec::new();
    for (row, color) in PEN_COLORS.into_iter().enumerate() {
        for (col, width) in PEN_WIDTHS.into_iter().enumerate() {
            let rgb = Rgb::from_rgb8(color[0], color[1], color[2]);
            for setting in [ToolSetting::PenColor(rgb), ToolSetting::PenWidth(width)] {
                send(d, Input::Edit(EditMessage::ToolSetting(setting, false)));
            }
            send(d, Input::Edit(EditMessage::SetTool(Tool::Draw)));
            let at = (30.0 + 72.0 * col as f32, 30.0 + 60.0 * row as f32);
            let (events, stroke) = path(viewer(d), at, row > 0);
            let (x, y) = events[0];
            send(
                d,
                Input::View(PdfMessage::Press {
                    x,
                    y,
                    clicks: 1,
                    link: None,
                }),
            );
            for &(x, y) in &events[1..] {
                send(d, Input::View(PdfMessage::Drag { x, y }));
            }
            let (x, y) = *events.last().unwrap();
            send(d, Input::View(PdfMessage::Release { x, y }));
            drawn.push((stroke, color, width));
        }
    }
    drawn
}

#[test]
fn every_pen_colour_and_width_reopens_as_drawn_in_only_the_intended_pdf() {
    let (dir, path) = fixture(&[]);
    let twin_dir = dir.path().join("other class");
    std::fs::create_dir(&twin_dir).unwrap();
    let twin = twin_dir.join("marked.pdf");
    std::fs::copy(&path, &twin).unwrap();
    let twin_bytes = std::fs::read(&twin).unwrap();

    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "");
    let other = setup(&mut driver, &twin, "");
    driver.send(Message::WindowFocused(id));
    let drawn = sweep(
        &mut driver,
        |d| d.viewer(id),
        |d, input| match input {
            Input::Edit(message) => edit(d, id, message),
            Input::View(message) => view(d, id, message),
        },
    );
    written(&mut driver, id, &path, |m| m.len() == drawn.len());

    let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    for ((stroke, color, width), mark) in drawn.iter().zip(&marks) {
        let what = format!("{color:?} {width} pt, zoom {}", stroke.zoom);
        let Kind::Ink(lines) = &mark.kind else {
            panic!("{what}: not ink: {mark:?}")
        };
        assert_eq!(lines.len(), 1, "{what}");
        let expected = smooth(&stroke.samples);
        assert_eq!(lines[0].len(), expected.len(), "{what}: point count");
        for (saved, shown) in lines[0].iter().zip(&expected) {
            assert!(
                (saved.x - shown.x).abs() < 0.01 && (saved.y - shown.y).abs() < 0.01,
                "{what}: saved {saved:?}, drawn {shown:?}"
            );
        }
        let worst = lines[0]
            .iter()
            .map(|&p| stroke.stray(p))
            .fold(0.0, f32::max);
        assert!(
            worst <= stroke.limit,
            "{what}: ink strays {worst:.2} pt from the pointer's path"
        );
        assert_eq!(mark.style.color.unwrap().channels(), *color, "{what}");
        assert_eq!(mark.style.line_width, *width, "{what}");
    }

    // The object eraser on a loop removes that whole smoothed stroke.
    let gone = marks[7].id.clone();
    let on_loop = &drawn[7].0;
    let (x, y) = driver
        .viewer(id)
        .layout
        .to_document(
            0,
            Point::new(on_loop.centre.x - on_loop.radius, on_loop.centre.y),
        )
        .unwrap();
    edit(&mut driver, id, EditMessage::SetTool(Tool::Eraser));
    edit(
        &mut driver,
        id,
        EditMessage::ToolSetting(ToolSetting::EraserMode(EraserMode::Object), false),
    );
    view(
        &mut driver,
        id,
        PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        },
    );
    view(&mut driver, id, PdfMessage::Release { x, y });
    written(&mut driver, id, &path, |m| m.len() == drawn.len() - 1);
    let after = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert!(after.iter().all(|a| a.id != gone));
    let kept: Vec<_> = marks.iter().filter(|a| a.id != gone).collect();
    assert_eq!(after.iter().collect::<Vec<_>>(), kept);

    driver.close_and_wait(id, WAIT);
    driver.close_and_wait(other, WAIT);
    assert_eq!(std::fs::read(&twin).unwrap(), twin_bytes);
    assert!(
        MupdfEngine
            .open(&twin)
            .unwrap()
            .annotations(0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn every_photo_pen_colour_and_width_exports_as_drawn_into_only_the_intended_photo() {
    let dir = crate::app::test_folder();
    let photo = dir.path().join("photo.png");
    ImageFixture::rgba(&photo, 1200, 1600, [255, 255, 255, 255]);
    let twin_dir = dir.path().join("other class");
    std::fs::create_dir(&twin_dir).unwrap();
    let twin = twin_dir.join("photo.png");
    std::fs::copy(&photo, &twin).unwrap();
    let twin_bytes = std::fs::read(&twin).unwrap();

    let (mut d, id) = Driver::new().with_file(&photo);
    let second = d.open(&twin);
    d.send(Message::WindowFocused(id));
    let doc = d.prev.doc(id);
    d.send_image(doc, Image::ToggleMarkup);
    assert!(d.run_until(WAIT, |d| d.images(id).unwrap().markup_ready_shown()));
    let scale = d.images(id).unwrap().agent_markup().unwrap().2;
    let drawn = sweep(
        &mut d,
        |d| d.images(id).unwrap().agent_markup().unwrap().1.unwrap(),
        |d, input| {
            let message = match input {
                Input::Edit(message) => pdf_window::Message::Edit(message),
                Input::View(message) => pdf_window::Message::Viewer(message),
            };
            d.send_image(doc, Image::Markup(0, message));
        },
    );
    d.send_image(doc, Image::Export);
    d.send_image(doc, Image::ExportFormat("png"));
    d.send_image(doc, Image::ExportTarget(Ok(Some((photo.clone(), vec![])))));
    assert!(d.run_until(WAIT, |d| {
        d.images(id)
            .unwrap()
            .notice_iter()
            .any(|text| text.contains(photo.to_string_lossy().as_ref()))
    }));
    d.send(Message::CloseRequested(id));
    assert!(d.run_until(WAIT, |d| d.closed.contains(&id)));

    let pixels = ::image::open(&photo).unwrap().to_rgb8();
    // How much of the pen colour a pixel shows over white, 0 to 1.
    let coverage = |x: u32, y: u32, color: [u8; 3]| {
        let p = pixels.get_pixel(x, y).0;
        let (i, contrast) = (0..3)
            .map(|i| (i, 255.0 - f32::from(color[i])))
            .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
        (255.0 - f32::from(p[i])) / contrast
    };
    for (stroke, color, width) in &drawn {
        let what = format!("{color:?} {width} pt, zoom {}", stroke.zoom);
        let px = |v: f32| (v * scale) as u32;
        // Across the middle of the tail: the pen's colour, as wide as chosen.
        let x = px((stroke.centre.x + stroke.radius + stroke.tail_end) / 2.0);
        let y = px(stroke.centre.y);
        let across: Vec<u32> = (y - 20..=y + 20)
            .filter(|&y| coverage(x, y, *color) > 0.5)
            .collect();
        let thick = across.len() as f32;
        let want = width * scale;
        assert!(
            (thick - want).abs() <= 1.5,
            "{what}: tail is {thick} px across, chose {want} px"
        );
        if want >= 3.0 {
            let fullest = (y - 20..=y + 20)
                .max_by(|&a, &b| coverage(x, a, *color).total_cmp(&coverage(x, b, *color)))
                .unwrap();
            let centre = pixels.get_pixel(x, fullest).0;
            for i in 0..3 {
                assert!(
                    centre[i].abs_diff(color[i]) <= 3,
                    "{what}: centre pixel {centre:?}"
                );
            }
        }
        // Inked pixels around the loop lie on the pointer's path, give or
        // take half a pixel.
        let reach = stroke.radius + width / 2.0 + 3.0 / stroke.zoom;
        let (x0, x1) = (
            px(stroke.centre.x - reach),
            px(stroke.centre.x + stroke.radius),
        );
        let (y0, y1) = (px(stroke.centre.y - reach), px(stroke.centre.y + reach));
        let mut worst: f32 = 0.0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                if coverage(x, y, *color) > 0.5 {
                    let p = Point::new((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
                    let pixel = 0.71 * stroke.zoom / scale;
                    worst = worst.max(stroke.stray(p) - width / 2.0 * stroke.zoom - pixel);
                }
            }
        }
        assert!(
            worst <= stroke.limit,
            "{what}: exported ink strays {worst:.2} pt from the pointer's path"
        );
    }
    assert_eq!(std::fs::read(&twin).unwrap(), twin_bytes);
    assert!(d.prev.windows.contains_key(&second));
}
