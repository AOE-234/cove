//! The picture of a tab's window that follows the pointer while the tab is
//! carried out of its row (wish 170): a small borderless window above the
//! others, which takes no clicks and never becomes the key window, so the
//! window the drag began in goes on following the pointer.

#![allow(unsafe_code)]

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSImage, NSView,
    NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSInteger, NSPoint, NSRect, NSSize};

/// Above document windows, as a floating panel is.
const FLOATING_LEVEL: NSInteger = 3;

thread_local! {
    static PREVIEW: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

struct Shown {
    window: Retained<NSWindow>,
    size: NSSize,
    /// Faded over drop cards (wish 172).
    faded: std::cell::Cell<bool>,
    /// Shown, not turned back into its tab over a tab bar.
    visible: std::cell::Cell<bool>,
    /// How strongly it shows, and when that last moved on (wish 186).
    alpha: std::cell::Cell<f64>,
    stepped: std::cell::Cell<Option<std::time::Instant>>,
}

impl Shown {
    fn alpha(&self, visible: bool) -> f64 {
        match (visible, self.faded.get()) {
            (false, _) => 0.0,
            (true, true) => FADED,
            (true, false) => 1.0,
        }
    }

    /// Moves its opacity on towards what it should be, most of the way in
    /// `FADE_SECONDS` (at once with Reduce Motion): whether it is still on
    /// its way.
    fn step(&self) -> bool {
        let target = self.alpha(self.visible.get());
        let now = std::time::Instant::now();
        let elapsed = self
            .stepped
            .replace(Some(now))
            .map_or(1.0 / 120.0, |then| now.duration_since(then).as_secs_f64())
            .clamp(1.0 / 240.0, 0.05);
        let current = self.alpha.get();
        let next = if crate::ui::motion::reduced() {
            target
        } else {
            target + (current - target) * (-elapsed * 3.0 / FADE_SECONDS).exp()
        };
        let next = if (next - target).abs() < 0.01 {
            target
        } else {
            next
        };
        if (next - current).abs() > f64::EPSILON {
            self.alpha.set(next);
            self.window.setAlphaValue(next);
        }
        if next == target {
            self.stepped.set(None);
        }
        next != target
    }
}

/// Shows `rgba` (`pixels` wide and high, straight alpha) as a picture
/// `size` points large with its top left corner at `corner`, in screen
/// points from the top left of the main screen; hidden unless `visible`.
pub fn show(rgba: &[u8], pixels: (u32, u32), size: (f64, f64), corner: (f64, f64), visible: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    close();
    let size = NSSize::new(size.0, size.1);
    let Some(image) = image(rgba, pixels, size) else {
        return;
    };
    let frame = NSRect::new(at(corner, size), size);
    // SAFETY: a borderless window made and used on the main thread; it is
    // kept alive by `PREVIEW` and closed by `close`, never released by
    // AppKit on its own.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(true);
    window.setIgnoresMouseEvents(true);
    window.setLevel(FLOATING_LEVEL);
    let view = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), size),
    );
    view.setWantsLayer(true);
    // SAFETY: a layer-backed view's layer takes an NSImage as its contents,
    // drawn to fill the layer (the picture has the layer's shape).
    unsafe {
        let layer: *mut AnyObject = msg_send![&*view, layer];
        if !layer.is_null() {
            let _: () = msg_send![layer, setContents: &*image];
        }
    }
    window.setContentView(Some(&view));
    window.setAlphaValue(if visible { 1.0 } else { 0.0 });
    window.orderFrontRegardless();
    window.invalidateShadow();
    PREVIEW.with(|preview| {
        *preview.borrow_mut() = Some(Shown {
            window,
            size,
            faded: std::cell::Cell::new(false),
            visible: std::cell::Cell::new(visible),
            alpha: std::cell::Cell::new(if visible { 1.0 } else { 0.0 }),
            stepped: std::cell::Cell::new(None),
        })
    });
}

/// Moves the picture's top left corner to `corner` (screen points from the
/// top left of the main screen), shown or hidden.
pub fn place(corner: (f64, f64), visible: bool) {
    PREVIEW.with(|preview| {
        if let Some(shown) = preview.borrow().as_ref() {
            shown.window.setFrameOrigin(at(corner, shown.size));
            shown.visible.set(visible);
            shown.step();
        }
    });
}

/// Fades the picture, so drop cards under it show through (wish 172), or
/// brings it back. Wish 186: it gets there smoothly, a step each frame
/// [`step_preview`] is called.
pub fn set_faded(faded: bool) {
    PREVIEW.with(|preview| {
        if let Some(shown) = preview.borrow().as_ref() {
            shown.faded.set(faded);
            shown.step();
        }
    });
}

/// Wish 186: moves the picture's opacity on towards what it should be
/// (shown, faded, or hidden over a tab bar), as a frame does. Whether it
/// is still on its way.
pub fn step_preview() -> bool {
    PREVIEW.with(|preview| preview.borrow().as_ref().is_some_and(|shown| shown.step()))
}

/// Wish 186, the reader: "it should nice and apple like". How long a window or
/// picture takes to fade as a drag passes over another window, and how
/// long a picture takes to fly into its tab or a window to glide home: as
/// short as AppKit's own window animations, so nothing ever waits on them.
pub const FADE_SECONDS: f64 = 0.16;
pub const FLIGHT_SECONDS: f64 = 0.19;

thread_local! {
    /// Pictures on their way into a tab or back out (wish 186), by number,
    /// until [`land_flight`] takes them away.
    static FLIGHTS: RefCell<Vec<(usize, Retained<NSWindow>)>> = const { RefCell::new(Vec::new()) };
    static NEXT_FLIGHT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A screen rectangle: its top left corner, in screen points from the top
/// left of the main screen, and its size.
pub type ScreenRect = (f64, f64, f64, f64);

/// Wish 186: a picture of a dragged window, to fly between the window and
/// the tab it becomes: `rgba` (`pixels` wide and high, straight alpha) shown
/// at `from`, `alpha` strong, taking no clicks, above the windows. Move it
/// with [`place_flight`] each frame and take it away with [`land_flight`].
pub fn fly(rgba: &[u8], pixels: (u32, u32), from: ScreenRect, alpha: f64) -> Option<usize> {
    let mtm = MainThreadMarker::new()?;
    let start = NSSize::new(from.2.max(1.0), from.3.max(1.0));
    let image = image(rgba, pixels, start)?;
    let frame = NSRect::new(at((from.0, from.1), start), start);
    // SAFETY: as in `show`: a borderless window made and used on the main
    // thread, kept alive by `FLIGHTS` until `land_flight` closes it.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(true);
    window.setIgnoresMouseEvents(true);
    window.setLevel(FLOATING_LEVEL);
    let view = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), start),
    );
    view.setWantsLayer(true);
    // Width and height follow the window as it shrinks or grows.
    view.setAutoresizingMask(objc2_app_kit::NSAutoresizingMaskOptions(18));
    // SAFETY: as in `show`; the layer stretches its contents to its bounds
    // (its default gravity) and rounds its corners as a window's are.
    unsafe {
        let layer: *mut AnyObject = msg_send![&*view, layer];
        if !layer.is_null() {
            let _: () = msg_send![layer, setContents: &*image];
            let _: () = msg_send![layer, setCornerRadius: 10.0_f64];
            let _: () = msg_send![layer, setMasksToBounds: true];
        }
    }
    window.setContentView(Some(&view));
    window.setAlphaValue(alpha);
    window.orderFrontRegardless();
    let id = NEXT_FLIGHT.with(|next| {
        let id = next.get();
        next.set(id + 1);
        id
    });
    FLIGHTS.with(|flights| flights.borrow_mut().push((id, window)));
    Some(id)
}

/// Picture `id` is at `rect`, `alpha` strong, this frame (wish 186).
pub fn place_flight(id: usize, rect: ScreenRect, alpha: f64) {
    FLIGHTS.with(|flights| {
        if let Some((_, window)) = flights.borrow().iter().find(|(flight, _)| *flight == id) {
            let size = NSSize::new(rect.2.max(1.0), rect.3.max(1.0));
            // Its layer scales the picture it already has; nothing is drawn
            // again.
            window.setFrame_display(NSRect::new(at((rect.0, rect.1), size), size), false);
            window.setAlphaValue(alpha);
        }
    });
}

/// Picture `id` has arrived: it goes.
pub fn land_flight(id: usize) {
    FLIGHTS.with(|flights| {
        let mut flights = flights.borrow_mut();
        if let Some(at) = flights.iter().position(|(flight, _)| *flight == id) {
            let (_, window) = flights.remove(at);
            window.orderOut(None);
            window.close();
        }
    });
}

/// The picture following a carried tab becomes a flight (wish 186), to fly
/// into the tab bar its tab joins instead of going at once: its number,
/// where it is, and how strongly it shows.
pub fn preview_to_flight() -> Option<(usize, ScreenRect, f64)> {
    let shown = PREVIEW.with(|preview| preview.borrow_mut().take())?;
    if let Some(view) = shown.window.contentView() {
        view.setAutoresizingMask(objc2_app_kit::NSAutoresizingMaskOptions(18));
    }
    let frame = shown.window.frame();
    let rect = (
        frame.origin.x,
        main_screen_height() - frame.origin.y - frame.size.height,
        frame.size.width,
        frame.size.height,
    );
    let alpha = shown.window.alphaValue();
    let id = NEXT_FLIGHT.with(|next| {
        let id = next.get();
        next.set(id + 1);
        id
    });
    FLIGHTS.with(|flights| flights.borrow_mut().push((id, shown.window)));
    Some((id, rect, alpha))
}

/// How strongly a picture or window shows while drop cards show through:
/// a faint ghost, so its own top bar, under the pointer and over the
/// cards, never muddles their words.
pub const FADED: f64 = 0.06;

/// Where the pointer is, in screen points from the top left of the main
/// screen (wish 172: while macOS moves a window by its top bar, Cove's
/// windows hear nothing of the pointer).
pub fn pointer() -> Option<(f64, f64)> {
    MainThreadMarker::new()?;
    let at = objc2_app_kit::NSEvent::mouseLocation();
    Some((at.x, main_screen_height() - at.y))
}

/// Whether the Cove window whose content view is `surface` is what the
/// screen shows under the pointer now, with only the window being dragged
/// (content view `dragged`) and Cove's own click-through pictures above it
/// (wish 172 review): it is on this desktop, not minimized, and no other
/// window, Cove's or another app's, covers it there. A window the reader cannot
/// see must never take a drop.
pub fn shown_at_pointer(surface: usize, dragged: Option<usize>) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let windows = objc2_app_kit::NSApplication::sharedApplication(mtm).windows();
    let find = |surface: usize| {
        windows.iter().find(|window| {
            window
                .contentView()
                .is_some_and(|view| Retained::as_ptr(&view) as usize == surface)
        })
    };
    let Some(target) = find(surface) else {
        return false;
    };
    if !target.isVisible() || target.isMiniaturized() || !target.isOnActiveSpace() {
        return false;
    }
    let skip = dragged.and_then(find).map(|window| window.windowNumber());
    let at = objc2_app_kit::NSEvent::mouseLocation();
    let mut below = 0;
    // From the top down: past the dragged window and pictures that take no
    // clicks, the first window there must be the target.
    for _ in 0..8 {
        let hit = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(at, below, mtm);
        if hit == target.windowNumber() {
            return true;
        }
        let passes = hit > 0
            && (Some(hit) == skip
                || windows
                    .iter()
                    .any(|window| window.windowNumber() == hit && window.ignoresMouseEvents()));
        if !passes {
            return false;
        }
        below = hit;
    }
    false
}

/// Whether the left mouse button is down now.
pub fn left_button_down() -> bool {
    objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1
}

/// Takes the picture away.
pub fn close() {
    PREVIEW.with(|preview| {
        if let Some(shown) = preview.borrow_mut().take() {
            shown.window.orderOut(None);
            shown.window.close();
        }
    });
}

/// AppKit measures the screen from the bottom left of the main screen.
fn at(corner: (f64, f64), size: NSSize) -> NSPoint {
    NSPoint::new(corner.0, main_screen_height() - corner.1 - size.height)
}

fn main_screen_height() -> f64 {
    // SAFETY: NSScreen's class methods are safe to call on the main thread;
    // the first screen is the one whose bottom left is AppKit's origin.
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if screens.is_null() {
            return 0.0;
        }
        let first: *mut AnyObject = msg_send![screens, firstObject];
        if first.is_null() {
            return 0.0;
        }
        let frame: NSRect = msg_send![first, frame];
        frame.size.height
    }
}

/// `rgba` as an image `size` points large.
fn image(rgba: &[u8], (width, height): (u32, u32), size: NSSize) -> Option<Retained<NSImage>> {
    if rgba.len() < (width * height * 4) as usize {
        return None;
    }
    // SAFETY: a null plane pointer asks AppKit to allocate the packed pixels.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width as NSInteger,
            height as NSInteger,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            (width * 4) as NSInteger,
            32,
        )
    }?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    let length = (width * height * 4) as usize;
    // SAFETY: AppKit allocated `length` bytes for the plane above.
    let target = unsafe { std::slice::from_raw_parts_mut(pixels, length) };
    // AppKit's bitmaps hold premultiplied alpha.
    for (out, pixel) in target
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        let alpha = u16::from(pixel[3]);
        for channel in 0..3 {
            out[channel] = ((u16::from(pixel[channel]) * alpha) / 255) as u8;
        }
        out[3] = pixel[3];
    }
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    Some(image)
}
