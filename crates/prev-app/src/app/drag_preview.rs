//! A picture of a tab's window under the pointer while the tab is carried
//! out of its row. It shows what is being dragged, sized from
//! the window it comes from, and becomes the tab again over a tab row
//! that would take it. The picture is a small borderless window above
//! the others, so it follows the pointer outside Cove's windows too.

use std::time::Duration;

use iced::{Point, Rectangle, Size, Vector};

use super::*;

/// The picture's width as a share of its window's, kept between limits so
/// it reads in Cove's smallest window and stays modest in a large one.
const SHARE: f32 = 0.3;
pub const MIN_WIDTH: f32 = 180.0;
pub const MAX_WIDTH: f32 = 300.0;
/// Its height is kept under this, for a tall window.
pub const MAX_HEIGHT: f32 = 220.0;
/// Its corners, in points of the picture.
const RADIUS: f32 = 8.0;
/// How long a picture waits for the window it turns into before it goes.
const WAIT_FOR_WINDOW: Duration = Duration::from_millis(1500);

/// Where and how large a picture of a window is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewFrame {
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
pub fn preview_frame(window: Size, row: Option<Rectangle>, from_x: f32) -> PreviewFrame {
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
pub struct Thumbnail {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Draws `shot` into `frame`'s picture away from the window's own work.
pub(super) fn shrink(
    shot: window::Screenshot,
    frame: PreviewFrame,
    ready: impl FnOnce(Option<Thumbnail>) -> Message + Send + 'static,
) -> Task<Message> {
    // A mid grey hairline reads on light and dark windows alike.
    let edge = [128, 128, 128, 96];
    let Size { width, height } = shot.size;
    Task::perform(
        prev::bg::spawn(move || {
            thumbnail(&shot.rgba, width, height, shot.scale_factor, frame, edge)
        }),
        move |picture| ready(picture.ok().flatten()),
    )
}

/// `shot` (RGBA, `width` by `height` pixels, `density` pixels to the
/// point) drawn into `frame`'s picture: the tab row left out, shrunk by
/// averaging, its corners rounded and edged with a hairline.
pub fn thumbnail(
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
pub struct DragPreview {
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
                prev::drag_preview_system::place(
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
        shrink(shot, preview.frame, move |picture| {
            Message::DragPreviewReady(ticket, picture)
        })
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
        prev::drag_preview_system::show(
            &picture.rgba,
            (picture.width, picture.height),
            (
                f64::from(preview.frame.size.width),
                f64::from(preview.frame.size.height),
            ),
            (f64::from(preview.corner().x), f64::from(preview.corner().y)),
            preview.visible,
        );
        // Over cards another window shows for it, it shows faded.
        if self
            .window_drop
            .as_ref()
            .is_some_and(|drop| drop.origin == window_drop::Origin::Tab && drop.armed.is_some())
        {
            prev::drag_preview_system::set_faded(true);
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
            prev::drag_preview_system::close();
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
