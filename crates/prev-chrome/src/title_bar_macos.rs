//! The macOS title bar, which prev's windows draw their own chrome behind:
//! the system bar is transparent, so prev's toolbar color runs up behind
//! the traffic lights and the title rather than the system's, which
//! macOS tints with the wallpaper.

#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit NSWindow title-bar and traffic-light positioning APIs"
)]

use objc2_app_kit::NSView;
use objc2_foundation::{NSString, NSUserDefaults};
use raw_window_handle::{RawWindowHandle, WindowHandle};

/// Left portion of a windowed PDF toolbar reserved for native controls.
/// AppKit's unified toolbar places the green zoom button through x = 79.
pub const BUTTONS_END: f32 = 82.;
pub const PDF_BAR_HEIGHT: f32 = 54.;

/// Borrow the AppKit content view only for the lifetime of the runtime's handle.
fn content_view(handle: WindowHandle<'_>) -> Option<&NSView> {
    objc2::MainThreadMarker::new()?;
    let RawWindowHandle::AppKit(mac) = handle.as_raw() else {
        return None;
    };
    // SAFETY: WindowHandle guarantees the view remains valid for this borrow.
    Some(unsafe { mac.ns_view.cast::<NSView>().as_ref() })
}

/// The height of the title bar over the window of the content view at
/// `view`, in points: what the window keeps above the area it lays content
/// out in. Zero in full screen, where the bar slides in over the content.
/// Call it on the main thread, where iced runs.
pub fn height(handle: WindowHandle<'_>) -> f32 {
    let Some(window) = content_view(handle).and_then(NSView::window) else {
        return 0.0;
    };
    let frame = window.frame();
    let content = window.contentLayoutRect();
    (frame.size.height - content.size.height).max(0.0) as f32
}

/// Does what a double-click on the title bar does in the user's settings
/// (Desktop & Dock, "Double-click a window's title bar to"): zoom,
/// minimize, or nothing. macOS does this itself only for clicks it
/// receives, and the ones on prev's content under the transparent bar go
/// to prev.
pub fn double_clicked(handle: WindowHandle<'_>) {
    let Some(window) = content_view(handle).and_then(NSView::window) else {
        return;
    };
    let defaults = NSUserDefaults::standardUserDefaults();
    let action = defaults
        .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
        .map(|action| action.to_string());
    match action.as_deref() {
        Some("Minimize") => window.performMiniaturize(None),
        Some("None") => {}
        // Older systems kept only whether it minimized.
        None if defaults.boolForKey(&NSString::from_str("AppleMiniaturizeOnDoubleClick")) => {
            window.performMiniaturize(None);
        }
        _ => window.performZoom(None),
    }
}

/// Keep native window grouping out of Cove's document lifecycle.
pub fn disable_automatic_window_tabbing() {
    let main = objc2::MainThreadMarker::new().expect("AppKit startup runs on the main thread");
    objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, main);
}

/// Also opt each window out of AppKit tabbing explicitly.
pub fn disallow_window_tabbing(handle: WindowHandle<'_>) {
    if let Some(window) = content_view(handle).and_then(NSView::window)
        && window.tabbingMode() != objc2_app_kit::NSWindowTabbingMode::Disallowed
    {
        window.setTabbingMode(objc2_app_kit::NSWindowTabbingMode::Disallowed);
    }
}

/// Give a windowed PDF reading window AppKit's native unified toolbar
/// styling so macOS itself centers the three window buttons in the reading
/// bar and tracks them steadily during live resize.
pub fn align_reading_buttons(handle: WindowHandle<'_>) {
    use objc2_app_kit::{
        NSTitlebarSeparatorStyle, NSToolbar, NSWindowStyleMask, NSWindowTitleVisibility,
        NSWindowToolbarStyle,
    };
    use objc2_foundation::NSObjectProtocol;

    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let Some(window) = content_view(handle).and_then(NSView::window) else {
        return;
    };
    if window.titlebarSeparatorStyle() != NSTitlebarSeparatorStyle::None {
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    }
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return;
    }

    match window.toolbar() {
        Some(toolbar) => {
            #[expect(
                deprecated,
                reason = "Hide the baseline of a toolbar already attached by AppKit"
            )]
            if toolbar.showsBaselineSeparator() {
                toolbar.setShowsBaselineSeparator(false);
            }
            if !toolbar.isVisible() {
                toolbar.setVisible(true);
            }
        }
        None => {
            let toolbar = NSToolbar::init(mtm.alloc());
            #[expect(
                deprecated,
                reason = "Hide the baseline before attaching the new native toolbar"
            )]
            toolbar.setShowsBaselineSeparator(false);
            toolbar.setAllowsUserCustomization(false);
            if toolbar.respondsToSelector(objc2::sel!(setAllowsDisplayModeCustomization:)) {
                toolbar.setAllowsDisplayModeCustomization(false);
            }
            toolbar.setVisible(true);
            window.setToolbar(Some(&toolbar));
        }
    }

    if window.toolbarStyle() != NSWindowToolbarStyle::Unified {
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
    }
    if !window.titlebarAppearsTransparent() {
        window.setTitlebarAppearsTransparent(true);
    }
    if window.titleVisibility() != NSWindowTitleVisibility::Hidden {
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    }
}

/// Keep `NSWindow`'s backing color and light/dark appearance aligned with Cove's
/// active toolbar chrome (`ui::Scheme::of(theme).chrome`) so AppKit's full-screen
/// reveal strip and window borders match Paper, Soft Stone, Espresso, System, or
/// Custom themes instead of showing a blank white strip.
pub fn paint_chrome(handle: WindowHandle<'_>, rgb: [f32; 3], dark: bool) {
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSColor, NSColorSpace,
    };

    let Some(window) = content_view(handle).and_then(NSView::window) else {
        return;
    };
    let [r, g, b] = rgb.map(|c| f64::from(c.clamp(0.0, 1.0)));
    let needs_color = window
        .backgroundColor()
        .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
        .is_none_or(|cur| {
            (cur.redComponent() - r).abs() > 0.002
                || (cur.greenComponent() - g).abs() > 0.002
                || (cur.blueComponent() - b).abs() > 0.002
                || (cur.alphaComponent() - 1.0).abs() > 0.002
        });
    if needs_color {
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
        window.setBackgroundColor(Some(&color));
    }

    let wanted_name = unsafe {
        if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        }
    };
    let needs_appearance = window
        .appearance()
        .is_none_or(|cur| &*cur.name() != wanted_name);
    if needs_appearance && let Some(appearance) = NSAppearance::appearanceNamed(wanted_name) {
        window.setAppearance(Some(&appearance));
    }
}

/// Shows the window at `alpha` (a window dragged over another
/// fades so the drop cards there show through it).
pub fn set_alpha(handle: WindowHandle<'_>, alpha: f64) {
    if let Some(window) = content_view(handle).and_then(NSView::window) {
        window.setAlphaValue(alpha);
    }
}

/// Suspend native window moves while Cove is arranging toolbar items.
pub fn set_movable(handle: WindowHandle<'_>, movable: bool) {
    if let Some(window) = content_view(handle).and_then(NSView::window) {
        window.setMovable(movable);
    }
}

/// Facts about a left-button press used to decide whether an empty top-bar
/// press should run the system title-bar double-click action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarPressFacts {
    pub window: isize,
    pub seq: u64,
    pub clicks: isize,
}

/// Decides whether an empty top-bar press should invoke the system title-bar
/// double-click action (Zoom, Minimize, or None). Window dragging itself is
/// owned natively by AppKit / WindowServer via `WinitView::mouseDownCanMoveWindow`
/// and transparent non-draggable control views, avoiding deferred
/// `performWindowDragWithEvent:` races.
pub fn should_double_click_bar(
    window: isize,
    full_screen: bool,
    current_down: Option<BarPressFacts>,
    last_press: Option<BarPressFacts>,
    last_handled_seq: Option<u64>,
) -> Option<u64> {
    if full_screen {
        return None;
    }
    let press = last_press
        .filter(|p| p.window == window)
        .or_else(|| current_down.filter(|p| p.window == window))?;
    if press.clicks == 2 && last_handled_seq != Some(press.seq) {
        Some(press.seq)
    } else {
        None
    }
}

thread_local! {
    static LAST_DOUBLE_CLICK_SEQ: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// A double-click on empty bar space runs the user's configured System Settings
/// title-bar action (Zoom, Minimize, or None) once, even if a trackpad pressure
/// event or button release arrived before this callback ran. Single-click drags
/// are handled natively by AppKit / WindowServer without calling
/// `performWindowDragWithEvent:`.
pub fn reading_bar_pressed(handle: WindowHandle<'_>) {
    use objc2_app_kit::{NSEventType, NSWindowStyleMask};
    let Some(window) = content_view(handle).and_then(NSView::window) else {
        return;
    };
    let current_down = window.currentEvent().and_then(|event| {
        (event.r#type() == NSEventType::LeftMouseDown).then(|| BarPressFacts {
            window: event.windowNumber(),
            seq: event.eventNumber().cast_unsigned() as u64,
            clicks: event.clickCount(),
        })
    });
    let last_press =
        winit::platform::macos::last_left_press().map(|(win, seq, clicks)| BarPressFacts {
            window: win,
            seq,
            clicks,
        });
    let last_handled = LAST_DOUBLE_CLICK_SEQ.with(std::cell::Cell::get);
    if let Some(seq) = should_double_click_bar(
        window.windowNumber(),
        window.styleMask().contains(NSWindowStyleMask::FullScreen),
        current_down,
        last_press,
        last_handled,
    ) {
        LAST_DOUBLE_CLICK_SEQ.with(|slot| slot.set(Some(seq)));
        double_clicked(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::{BarPressFacts, should_double_click_bar};

    #[test]
    fn double_click_fires_even_after_current_event_is_replaced_by_pressure_or_up() {
        let press = BarPressFacts {
            window: 42,
            seq: 7,
            clicks: 2,
        };
        assert_eq!(
            should_double_click_bar(42, false, None, Some(press), None),
            Some(7)
        );
    }

    #[test]
    fn double_click_deduplicates_same_press_and_allows_next_double_click_to_unzoom() {
        let first = BarPressFacts {
            window: 42,
            seq: 7,
            clicks: 2,
        };
        assert_eq!(
            should_double_click_bar(42, false, Some(first), Some(first), Some(7)),
            None
        );
        let second = BarPressFacts {
            window: 42,
            seq: 9,
            clicks: 2,
        };
        assert_eq!(
            should_double_click_bar(42, false, Some(second), Some(second), Some(7)),
            Some(9)
        );
    }

    #[test]
    fn single_click_triple_click_other_window_and_fullscreen_do_not_zoom() {
        let single = BarPressFacts {
            window: 42,
            seq: 1,
            clicks: 1,
        };
        let triple = BarPressFacts {
            window: 42,
            seq: 2,
            clicks: 3,
        };
        let double = BarPressFacts {
            window: 42,
            seq: 3,
            clicks: 2,
        };
        let other_window = BarPressFacts {
            window: 99,
            seq: 4,
            clicks: 2,
        };
        assert_eq!(
            should_double_click_bar(42, false, Some(single), Some(single), None),
            None
        );
        assert_eq!(
            should_double_click_bar(42, false, Some(triple), Some(triple), None),
            None
        );
        assert_eq!(
            should_double_click_bar(42, true, Some(double), Some(double), None),
            None
        );
        assert_eq!(
            should_double_click_bar(42, false, None, Some(other_window), None),
            None
        );
        // Falls back to current_down on the target window when last_press was on another window.
        assert_eq!(
            should_double_click_bar(42, false, Some(double), Some(other_window), None),
            Some(3)
        );
    }
}
