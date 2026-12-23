//! The picture of a tab's window that follows the pointer while the tab is
//! carried out of its row, and pictures flying into a tab or
//! back out: small windows above the others that take no clicks.
//!
//! Screen points are pixels of the desktop over the main display's scale.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use prev_windows::overlay::Floating;
use prev_windows::{display, pointer as mouse};

/// How long a window or picture takes to fade as a drag passes over another
/// window, and how long a picture takes to fly.
pub const FADE_SECONDS: f64 = 0.16;
pub const FLIGHT_SECONDS: f64 = 0.19;

/// How strongly a picture or window shows while drop cards show through.
pub const FADED: f64 = 0.06;

/// A screen rectangle: its top left corner and its size.
pub type ScreenRect = (f64, f64, f64, f64);

struct Shown {
    picture: Floating,
    corner: Cell<(f64, f64)>,
    size: (f64, f64),
    /// Faded over drop cards.
    faded: Cell<bool>,
    /// Shown, not turned back into its tab over a tab bar.
    visible: Cell<bool>,
    alpha: Cell<f64>,
    stepped: Cell<Option<Instant>>,
}

thread_local! {
    static PREVIEW: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// Pictures on their way, by number, until [`land_flight`].
    static FLIGHTS: RefCell<Vec<(usize, Floating)>> = const { RefCell::new(Vec::new()) };
    static NEXT_FLIGHT: Cell<usize> = const { Cell::new(0) };
}

fn pixels((x, y, width, height): ScreenRect) -> [i32; 4] {
    let scale = display::main_scale();
    [x, y, width, height].map(|side| (side * scale).round() as i32)
}

impl Shown {
    fn place(&self) {
        let ((x, y), (width, height)) = (self.corner.get(), self.size);
        self.picture
            .place(pixels((x, y, width, height)), self.alpha.get());
    }

    /// Moves its opacity on towards what it should be, most of the way in
    /// `FADE_SECONDS` (at once without animations): whether it is still on
    /// its way.
    fn step(&self) -> bool {
        let target = match (self.visible.get(), self.faded.get()) {
            (false, _) => 0.0,
            (true, true) => FADED,
            (true, false) => 1.0,
        };
        let now = Instant::now();
        let elapsed = self
            .stepped
            .replace(Some(now))
            .map_or(1.0 / 120.0, |then| now.duration_since(then).as_secs_f64())
            .clamp(1.0 / 240.0, 0.05);
        let mut next = if crate::ui::motion::reduced() {
            target
        } else {
            target + (self.alpha.get() - target) * (-elapsed * 3.0 / FADE_SECONDS).exp()
        };
        if (next - target).abs() < 0.01 {
            next = target;
            self.stepped.set(None);
        }
        self.alpha.set(next);
        self.place();
        next != target
    }
}

/// Shows `rgba` (`pixels` wide and high) as a picture `size` points large
/// with its top left corner at `corner`; hidden unless `visible`.
pub fn show(
    rgba: &[u8],
    picture_pixels: (u32, u32),
    size: (f64, f64),
    corner: (f64, f64),
    visible: bool,
) {
    close();
    let alpha = if visible { 1.0 } else { 0.0 };
    let rect = pixels((corner.0, corner.1, size.0, size.1));
    let Some(picture) = Floating::new(rgba, picture_pixels, rect, alpha, true) else {
        return;
    };
    PREVIEW.set(Some(Shown {
        picture,
        corner: Cell::new(corner),
        size,
        faded: Cell::new(false),
        visible: Cell::new(visible),
        alpha: Cell::new(alpha),
        stepped: Cell::new(None),
    }));
}

/// Moves the picture's top left corner to `corner`, shown or hidden.
pub fn place(corner: (f64, f64), visible: bool) {
    PREVIEW.with_borrow(|preview| {
        if let Some(shown) = preview {
            shown.corner.set(corner);
            shown.visible.set(visible);
            shown.step();
        }
    });
}

/// Fades the picture, so drop cards under it show through, or brings it
/// back, a step each frame [`step_preview`] is called.
pub fn set_faded(faded: bool) {
    PREVIEW.with_borrow(|preview| {
        if let Some(shown) = preview {
            shown.faded.set(faded);
            shown.step();
        }
    });
}

/// Moves the picture's opacity on, as a frame does. Whether it is still on
/// its way.
pub fn step_preview() -> bool {
    PREVIEW.with_borrow(|preview| preview.as_ref().is_some_and(Shown::step))
}

fn take_off(picture: Floating) -> usize {
    let id = NEXT_FLIGHT.replace(NEXT_FLIGHT.get() + 1);
    FLIGHTS.with_borrow_mut(|flights| flights.push((id, picture)));
    id
}

/// A picture of a dragged window, to fly between the window and the tab it
/// becomes. Move it with [`place_flight`] each frame and take it away with
/// [`land_flight`].
pub fn fly(rgba: &[u8], picture_pixels: (u32, u32), from: ScreenRect, alpha: f64) -> Option<usize> {
    Floating::new(rgba, picture_pixels, pixels(from), alpha, false).map(take_off)
}

/// Picture `id` is at `rect`, `alpha` strong, this frame.
pub fn place_flight(id: usize, rect: ScreenRect, alpha: f64) {
    FLIGHTS.with_borrow(|flights| {
        if let Some((_, picture)) = flights.iter().find(|(flight, _)| *flight == id) {
            picture.place(pixels(rect), alpha);
        }
    });
}

/// Picture `id` has arrived: it goes.
pub fn land_flight(id: usize) {
    FLIGHTS.with_borrow_mut(|flights| flights.retain(|(flight, _)| *flight != id));
}

/// The picture following a carried tab becomes a flight, into the tab bar
/// its tab joins: its number, where it is, and how strongly it shows.
pub fn preview_to_flight() -> Option<(usize, ScreenRect, f64)> {
    let shown = PREVIEW.take()?;
    let ((x, y), (width, height)) = (shown.corner.get(), shown.size);
    let (_, alpha) = shown.picture.now();
    Some((take_off(shown.picture), (x, y, width, height), alpha))
}

/// Where the pointer is on the screen.
pub fn pointer() -> Option<(f64, f64)> {
    let (x, y) = mouse::on_screen()?;
    let scale = display::main_scale();
    Some((f64::from(x) / scale, f64::from(y) / scale))
}

/// Whether Cove's window `surface` is what the screen shows under the
/// pointer, with only the window being dragged and pictures that take no
/// clicks above it. A window nobody can see must never take a drop.
pub fn shown_at_pointer(surface: usize, dragged: Option<usize>) -> bool {
    mouse::shown_under(surface, dragged)
}

/// Whether the main mouse button is down now.
pub fn left_button_down() -> bool {
    mouse::button_held()
}

/// Takes the picture away.
pub fn close() {
    PREVIEW.take();
}
