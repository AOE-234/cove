//! Look Up on macOS: a force click on a word shows the system's
//! definition panel for it, as Preview does, over the word itself.

#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit Look Up dictionary popover Objective-C FFI"
)]

use objc2::MainThreadMarker;
#[cfg(not(any(test, feature = "test-support")))]
use objc2::msg_send;
#[cfg(not(any(test, feature = "test-support")))]
use objc2::rc::Retained;
#[cfg(not(any(test, feature = "test-support")))]
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::{NSApplication, NSEvent, NSWindow};
#[cfg(not(any(test, feature = "test-support")))]
use objc2_foundation::{NSPoint, NSString};

#[cfg(any(test, feature = "test-support"))]
type RecordedLookup = (String, (f64, f64), f64);

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    static RECORDED: std::cell::RefCell<Vec<RecordedLookup>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn take_recorded() -> Vec<RecordedLookup> {
    RECORDED.with(|calls| std::mem::take(&mut *calls.borrow_mut()))
}

/// Live pointer position in the key window's content view (points from its top left).
/// Returns `None` unless Cove is active, the key window is visible, and the
/// pointer is unobstructed over that window.
pub fn pointer_in_key_window() -> Option<(f64, f64)> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    if !app.isActive() {
        return None;
    }
    let window = app.keyWindow()?;
    if !window.isVisible() {
        return None;
    }
    let hit =
        NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(NSEvent::mouseLocation(), 0, mtm);
    if hit != window.windowNumber() {
        return None;
    }
    let view = window.contentView()?;
    let at = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    Some((at.x, at.y))
}

/// Shows the definition of `word`, whose baseline starts at `at` in the key
/// window's view (points from its top left) and whose text is about `size`
/// points tall, so the system's highlight sits on the word.
pub fn show(word: &str, at: (f64, f64), size: f64) {
    let word = word.trim();
    if word.is_empty() {
        return;
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        RECORDED.with(|calls| calls.borrow_mut().push((word.to_owned(), at, size)));
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        if !app.isActive() {
            return;
        }
        let Some(window) = app.keyWindow() else {
            return;
        };
        if !window.isVisible() {
            return;
        }
        let Some(view) = window.contentView() else {
            return;
        };
        let (Some(font_class), Some(dictionary_class), Some(string_class)) = (
            AnyClass::get(c"NSFont"),
            AnyClass::get(c"NSDictionary"),
            AnyClass::get(c"NSAttributedString"),
        ) else {
            return;
        };
        // SAFETY: plain AppKit and Foundation calls on the main thread, with
        // arguments of the types the selectors take.
        unsafe {
            let bounds = view.bounds();
            let clamped_x = if bounds.size.width > 32.0 {
                at.0.clamp(16.0, bounds.size.width - 16.0)
            } else {
                at.0.max(0.0)
            };
            let clamped_y = if bounds.size.height > 40.0 {
                at.1.clamp(24.0, bounds.size.height - 16.0)
            } else {
                at.1.max(0.0)
            };
            let clamped_size = size.clamp(10.0, 36.0);
            let font: Retained<AnyObject> = msg_send![font_class, systemFontOfSize: clamped_size];
            let key = NSString::from_str("NSFont");
            let attributes: Retained<AnyObject> =
                msg_send![dictionary_class, dictionaryWithObject: &*font, forKey: &*key];
            let text = NSString::from_str(word);
            let allocated: *mut AnyObject = msg_send![string_class, alloc];
            let string: Retained<AnyObject> = Retained::from_raw(msg_send![
                allocated,
                initWithString: &*text,
                attributes: &*attributes
            ])
            .expect("an attributed string");
            let _: () = msg_send![
                &*view,
                showDefinitionForAttributedString: &*string,
                atPoint: NSPoint::new(clamped_x, clamped_y)
            ];
        }
    }
}
