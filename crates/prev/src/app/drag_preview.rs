//! A picture of a tab's window under the pointer while the tab is carried
//! out of its row (wish 170). It shows what is being dragged, sized from
//! the window it comes from, and becomes the tab again over a tab row
//! that would take it. The picture is a small borderless Mac window above
//! the others, so it follows the pointer outside Cove's windows too.

use std::time::Duration;

use iced::{Point, Rectangle, Size, Vector};

use super::*;

/// The picture's width as a share of its window's, kept between limits so
/// it reads in Cove's smallest window and stays modest in a large one.
const SHARE: f32 = 0.3;
const MIN_WIDTH: f32 = 180.0;
const MAX_WIDTH: f32 = 300.0;
/// Its height is kept under this, for a tall window.
const MAX_HEIGHT: f32 = 220.0;
/// Its corners, in points of the picture.
const RADIUS: f32 = 8.0;
/// How long a picture waits for the window it turns into before it goes.
const WAIT_FOR_WINDOW: Duration = Duration::from_millis(1500);

/// Where and how large a picture of a window is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PreviewFrame {
    /// The picture's size in points.
    pub size: Size,
    /// The picture is the window drawn at this scale.
    pub scale: f32,
    /// Where the pointer holds the picture, from its top left corner: the
    /// spot of the top bar the new window will open under the pointer.
    pub anchor: Vector,
    /// The window's tab row, left out of the picture: from this height,
    /// this tall, in the window's points.
    pub cut: Option<(f32, f32)>,
}

/// The picture of a window `window` large whose tab row is at `row`, for
/// a tab pressed `from_x` in from the window's left edge.
pub(crate) fn preview_frame(window: Size, row: Option<Rectangle>, from_x: f32) -> PreviewFrame {
    let cut = row
        .map(|row| (row.y.max(0.0), row.height))
        .filter(|&(top, height)| height > 0.0 && top + height < window.height);
    let content = window.height - cut.map_or(0.0, |(_, height)| height);
    let width = (window.width * SHARE)
        .clamp(MIN_WIDTH, MAX_WIDTH)
        .min(window.width);
    let mut scale = width / window.width.max(1.0);
    if content * scale > MAX_HEIGHT {
        scale = MAX_HEIGHT / content.max(1.0);
    }
    PreviewFrame {
        size: Size::new(window.width * scale, content * scale),
        scale,
        anchor: Vector::new(
            from_x.clamp(0.0, window.width) * scale,
            tab_move::GRAB_TOP * scale,
        ),
        cut,
    }
}

/// A picture ready to show: premultiplied-free RGBA, `width` by `height`
/// pixels.
#[derive(Debug, Clone)]
pub(crate) struct Thumbnail {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// `shot` (RGBA, `width` by `height` pixels, `density` pixels to the
/// point) drawn into `frame`'s picture: the tab row left out, shrunk by
/// averaging, its corners rounded and edged with a hairline.
pub(crate) fn thumbnail(
    shot: &[u8],
    width: u32,
    height: u32,
    density: f32,
    frame: PreviewFrame,
    edge: [u8; 4],
) -> Option<Thumbnail> {
    if width == 0 || height == 0 || shot.len() < (width * height * 4) as usize {
        return None;
    }
    // The window's rows of pixels, without its tab row.
    let (cut_top, cut_rows) = frame.cut.map_or((0, 0), |(top, rows)| {
        let top = ((top * density).round() as u32).min(height);
        (top, ((rows * density).round() as u32).min(height - top))
    });
    let kept = height - cut_rows;
    let source_row = |y: u32| if y < cut_top { y } else { y + cut_rows };
    let out_w = ((frame.size.width * density).round() as u32).clamp(1, width);
    let out_h = ((frame.size.height * density).round() as u32).clamp(1, kept.max(1));
    let mut out = vec![0u8; (out_w * out_h * 4) as usize];
    for oy in 0..out_h {
        let y0 = oy * kept / out_h;
        let y1 = ((oy + 1) * kept / out_h).max(y0 + 1).min(kept);
        for ox in 0..out_w {
            let x0 = ox * width / out_w;
            let x1 = ((ox + 1) * width / out_w).max(x0 + 1).min(width);
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                let row = (source_row(y) * width) as usize * 4;
                for x in x0..x1 {
                    let at = row + x as usize * 4;
                    for (total, &value) in sum.iter_mut().zip(&shot[at..at + 4]) {
                        *total += u32::from(value);
                    }
                }
            }
            let count = (y1 - y0) * (x1 - x0);
            let at = ((oy * out_w + ox) * 4) as usize;
            for (pixel, total) in out[at..at + 4].iter_mut().zip(sum) {
                *pixel = (total / count) as u8;
            }
            out[at + 3] = 255;
        }
    }
    round_corners(&mut out, out_w, out_h, RADIUS * density, edge, density);
    Some(Thumbnail {
        rgba: out,
        width: out_w,
        height: out_h,
    })
}

/// Rounds `rgba`'s corners to `radius` pixels, smoothly, and draws a
/// hairline `edge` (one point wide) just inside its outline.
fn round_corners(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    radius: f32,
    edge: [u8; 4],
    density: f32,
) {
    let line = density.max(1.0);
    let (w, h) = (width as f32, height as f32);
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // How far inside the rounded outline this pixel's centre is.
            let cx = px.clamp(radius, w - radius);
            let cy = py.clamp(radius, h - radius);
            let inside = if (px - cx).abs() > 0.0 && (py - cy).abs() > 0.0 {
                radius - ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
            } else {
                px.min(w - px).min(py).min(h - py)
            };
            let at = ((y * width + x) * 4) as usize;
            let pixel = &mut rgba[at..at + 4];
            // The hairline, blended over the picture.
            let ink = (line + 0.5 - inside).clamp(0.0, 1.0) * f32::from(edge[3]) / 255.0;
            for channel in 0..3 {
                pixel[channel] = (f32::from(pixel[channel]) * (1.0 - ink)
                    + f32::from(edge[channel]) * ink)
                    .round() as u8;
            }
            // Outside the outline it fades out over one pixel.
            pixel[3] = (f32::from(pixel[3]) * (inside + 0.5).clamp(0.0, 1.0)).round() as u8;
        }
    }
}

/// The picture following a carried tab, while there is one.
#[derive(Debug, Clone)]
pub(crate) struct DragPreview {
    pub source: window::Id,
    pub doc: DocId,
    pub frame: PreviewFrame,
    /// Which picture this is, so a late screenshot of an earlier drag is
    /// not shown.
    pub ticket: u64,
    /// The pointer's place on the screen, top left first, in points.
    pub pointer: Point,
    /// Shown now: away from any tab row that would take the tab.
    pub visible: bool,
    /// The picture is drawn and on screen.
    pub ready: bool,
    /// Let go: the picture stays until the new window opens there.
    pub awaiting_window: bool,
}

impl DragPreview {
    /// The picture's top left corner on the screen.
    pub fn corner(&self) -> Point {
        self.pointer - self.frame.anchor
    }
}

impl Prev {
    /// The picture of tab `doc`'s window follows the pointer at `screen`,
    /// or turns back into the tab over a row that takes it (`over_row`),
    /// or goes (`None`).
    pub(super) fn follow_preview(
        &mut self,
        id: window::Id,
        doc: DocId,
        screen: Option<Point>,
        over_row: bool,
    ) -> Task<Message> {
        let Some(screen) = screen else {
            self.close_preview();
            return Task::none();
        };
        if let Some(preview) = self
            .drag_preview
            .as_mut()
            .filter(|preview| preview.doc == doc && preview.source == id)
        {
            preview.pointer = screen;
            preview.visible = !over_row;
            if preview.ready {
                #[cfg(target_os = "macos")]
                prev::drag_preview_macos::place(
                    (f64::from(preview.corner().x), f64::from(preview.corner().y)),
                    preview.visible,
                );
            }
            return Task::none();
        }
        self.close_preview();
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let from_x = window.strip.held_from().map_or(0.0, |from| from.x);
        let row = window.strip.bounds.get();
        let frame = preview_frame(window.size, row, from_x);
        self.preview_ticket += 1;
        let ticket = self.preview_ticket;
        self.drag_preview = Some(DragPreview {
            source: id,
            doc,
            frame,
            ticket,
            pointer: screen,
            visible: !over_row,
            ready: false,
            awaiting_window: false,
        });
        window::screenshot(id).map(move |shot| Message::DragPreviewShot(ticket, shot))
    }

    /// The window was drawn for the picture: shrink it away from the
    /// window's own work.
    pub(super) fn preview_shot(&mut self, ticket: u64, shot: window::Screenshot) -> Task<Message> {
        let Some(preview) = self
            .drag_preview
            .as_ref()
            .filter(|preview| preview.ticket == ticket)
        else {
            return Task::none();
        };
        let frame = preview.frame;
        // A mid grey hairline reads on light and dark windows alike.
        let edge = [128, 128, 128, 96];
        Task::perform(
            async move {
                thumbnail(
                    &shot.rgba,
                    shot.size.width,
                    shot.size.height,
                    shot.scale_factor,
                    frame,
                    edge,
                )
            },
            move |picture| Message::DragPreviewReady(ticket, picture),
        )
    }

    /// The picture is drawn: put it under the pointer.
    pub(super) fn preview_ready(
        &mut self,
        ticket: u64,
        picture: Option<Thumbnail>,
    ) -> Task<Message> {
        let Some(preview) = self
            .drag_preview
            .as_mut()
            .filter(|preview| preview.ticket == ticket && !preview.awaiting_window)
        else {
            return Task::none();
        };
        let Some(picture) = picture else {
            return Task::none();
        };
        preview.ready = true;
        #[cfg(target_os = "macos")]
        prev::drag_preview_macos::show(
            &picture.rgba,
            (picture.width, picture.height),
            (
                f64::from(preview.frame.size.width),
                f64::from(preview.frame.size.height),
            ),
            (f64::from(preview.corner().x), f64::from(preview.corner().y)),
            preview.visible,
        );
        #[cfg(not(target_os = "macos"))]
        let _ = picture;
        // Over cards another window shows for it, it shows faded (wish 172).
        #[cfg(target_os = "macos")]
        if self
            .window_drop
            .as_ref()
            .is_some_and(|drop| drop.origin == window_drop::Origin::Tab && drop.armed.is_some())
        {
            prev::drag_preview_macos::set_faded(true);
        }
        let Some(preview) = self.drag_preview.as_ref() else {
            return Task::none();
        };
        if let Some(window) = self.windows.get(&preview.source) {
            window.strip.set_previewed(true);
        }
        Task::none()
    }

    /// The tab was let go and opens a window of its own: the picture stays
    /// where it is until that window is up.
    pub(super) fn await_preview_window(&mut self) -> Task<Message> {
        let Some(preview) = self.drag_preview.as_mut() else {
            return Task::none();
        };
        preview.awaiting_window = true;
        let ticket = preview.ticket;
        Task::perform(futures_timer::Delay::new(WAIT_FOR_WINDOW), move |()| {
            Message::DragPreviewExpired(ticket)
        })
    }

    /// The picture goes.
    pub(super) fn close_preview(&mut self) {
        if let Some(preview) = self.drag_preview.take() {
            if let Some(window) = self.windows.get(&preview.source) {
                window.strip.set_previewed(false);
            }
            #[cfg(target_os = "macos")]
            prev::drag_preview_macos::close();
        }
    }

    /// The picture of an earlier drag, if it is still up, goes.
    pub(super) fn expire_preview(&mut self, ticket: u64) {
        if self
            .drag_preview
            .as_ref()
            .is_some_and(|preview| preview.ticket == ticket)
        {
            self.close_preview();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reader, 9 Dec ("make sure it looks good on all sizes of the windows"):
    /// from Cove's smallest window through half a screen and the usual
    /// sizes to a large display, the picture is the window scaled down
    /// whole, never huge and never a speck, held by its top bar where the
    /// tab was.
    #[test]
    fn a_drag_preview_is_sized_from_its_window_at_every_size() {
        let row = |width: f32| Rectangle::new(Point::new(0.0, 54.0), Size::new(width, 32.0));
        let sizes = [
            (420.0, 320.0),   // Cove's smallest window
            (420.0, 900.0),   // narrow and tall
            (640.0, 480.0),   // small
            (756.0, 945.0),   // half of a 15-inch screen
            (900.0, 700.0),   // a new window
            (1200.0, 800.0),  // typical
            (1512.0, 945.0),  // the whole 15-inch screen
            (1728.0, 1080.0), // the whole 16-inch screen
            (2560.0, 1410.0), // a large display
        ];
        for (width, height) in sizes {
            let window = Size::new(width, height);
            for from_x in [0.0, width / 3.0, width] {
                let frame = preview_frame(window, Some(row(width)), from_x);
                let at = format!("{width}×{height}, pressed {from_x} in");
                assert!(
                    (MIN_WIDTH - 0.5..=MAX_WIDTH + 0.5).contains(&frame.size.width)
                        || frame.size.height >= MAX_HEIGHT - 0.5,
                    "{at}: {:?} is not between {MIN_WIDTH} and {MAX_WIDTH} wide",
                    frame.size
                );
                assert!(frame.size.width <= MAX_WIDTH + 0.5, "{at}: too wide");
                assert!(frame.size.height <= MAX_HEIGHT + 0.5, "{at}: too tall");
                // Never a speck: its long side at least 180 points, its
                // short side at least 100.
                let (long, short) = if frame.size.width > frame.size.height {
                    (frame.size.width, frame.size.height)
                } else {
                    (frame.size.height, frame.size.width)
                };
                assert!(
                    long >= MIN_WIDTH - 0.5 && short >= 100.0,
                    "{at}: {:?} is too small to read",
                    frame.size
                );
                assert!(
                    frame.size.width < width / 2.0,
                    "{at}: not much smaller than its window"
                );
                // The window's shape, less its tab row, kept.
                let shape = width / (height - 32.0);
                assert!(
                    (frame.size.width / frame.size.height - shape).abs() < 0.01,
                    "{at}: the picture is stretched"
                );
                // Held where the new window's top bar will be under the
                // pointer, inside the picture.
                assert!(
                    (frame.anchor.x - from_x * frame.scale).abs() < 0.01
                        && (0.0..=frame.size.width).contains(&frame.anchor.x),
                    "{at}: held at {:?}",
                    frame.anchor
                );
                assert!((frame.anchor.y - tab_move::GRAB_TOP * frame.scale).abs() < 0.01);
                assert_eq!(frame.cut, Some((54.0, 32.0)));
            }
        }
        // A window without a tab row keeps all of itself.
        let whole = preview_frame(Size::new(900.0, 700.0), None, 100.0);
        assert_eq!(whole.cut, None);
        assert!((whole.size.width / whole.size.height - 900.0 / 700.0).abs() < 0.01);
    }

    /// The picture leaves the tab row out, keeps the top bar and the page,
    /// and has round, see-through corners and a hairline edge.
    #[test]
    fn the_preview_picture_leaves_out_the_tab_row_and_rounds_its_corners() {
        let (width, height, density) = (900u32 * 2, 700u32 * 2, 2.0);
        let mut shot = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            let color = match y / 2 {
                0..54 => [40, 80, 200, 255],  // top bar: blue
                54..86 => [220, 30, 30, 255], // tab row: red
                _ => [250, 250, 250, 255],    // page: white
            };
            for x in 0..width {
                let at = ((y * width + x) * 4) as usize;
                shot[at..at + 4].copy_from_slice(&color);
            }
        }
        let row = Rectangle::new(Point::new(0.0, 54.0), Size::new(900.0, 32.0));
        let frame = preview_frame(Size::new(900.0, 700.0), Some(row), 300.0);
        let picture = thumbnail(&shot, width, height, density, frame, [128, 128, 128, 96]).unwrap();
        assert_eq!(picture.width, (frame.size.width * density).round() as u32);
        assert_eq!(picture.height, (frame.size.height * density).round() as u32);
        let pixel = |x: u32, y: u32| {
            let at = ((y * picture.width + x) * 4) as usize;
            [
                picture.rgba[at],
                picture.rgba[at + 1],
                picture.rgba[at + 2],
                picture.rgba[at + 3],
            ]
        };
        let (w, h) = (picture.width, picture.height);
        // No red: the tab row is left out.
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let [r, g, b, _] = pixel(x, y);
                assert!(
                    !(r > 150 && g < 100 && b < 100),
                    "the tab row shows at {x},{y}"
                );
            }
        }
        // The top bar at the top, the page below.
        let [r, g, b, a] = pixel(w / 2, (10.0 * density) as u32);
        assert!(
            b > 150 && r < 100 && g < 120 && a == 255,
            "no top bar: {r},{g},{b},{a}"
        );
        let [r, g, b, a] = pixel(w / 2, h / 2);
        assert!(
            r > 240 && g > 240 && b > 240 && a == 255,
            "no page: {r},{g},{b},{a}"
        );
        // See-through corners, opaque edges between them.
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(pixel(x, y)[3], 0, "corner {x},{y} is not round");
        }
        assert_eq!(pixel(w / 2, 0)[3], 255);
        assert_eq!(pixel(0, h / 2)[3], 255);
        // The hairline darkens the page's edge, not its middle.
        let edge = pixel(1, h / 2);
        let inside = pixel(20, h / 2);
        assert!(
            edge[0] < inside[0] - 20,
            "no edge: {edge:?} beside {inside:?}"
        );
    }
}
