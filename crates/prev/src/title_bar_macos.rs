//! The macOS title bar, which prev's windows draw their own chrome behind:
//! the system bar is transparent, so prev's toolbar color runs up behind
//! the traffic lights and the title rather than the system's, which
//! macOS tints with the wallpaper.

#![allow(unsafe_code)]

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
            #[allow(deprecated)]
            if toolbar.showsBaselineSeparator() {
                toolbar.setShowsBaselineSeparator(false);
            }
            if !toolbar.isVisible() {
                toolbar.setVisible(true);
            }
        }
        None => {
            let toolbar = NSToolbar::init(mtm.alloc());
            #[allow(deprecated)]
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

/// Suspend native window moves while Cove is arranging toolbar items.
pub fn set_movable(handle: WindowHandle<'_>, movable: bool) {
    if let Some(window) = content_view(handle).and_then(NSView::window) {
        window.setMovable(movable);
    }
}

/// AppKit's click count lets a double-click take the user's configured
/// title-bar action without also starting a window drag on that press.
pub fn reading_bar_pressed(handle: WindowHandle<'_>) {
    use objc2_app_kit::{NSEventType, NSWindowStyleMask};
    let Some(window) = content_view(handle).and_then(NSView::window) else {
        return;
    };
    let Some(event) = window.currentEvent() else {
        return;
    };
    let kind = event.r#type();
    if window.styleMask().contains(NSWindowStyleMask::FullScreen)
        || !matches!(
            kind,
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
        )
        || event.windowNumber() != window.windowNumber()
    {
        return;
    }
    if kind == NSEventType::LeftMouseDown && event.clickCount() == 2 {
        double_clicked(handle);
    } else {
        window.performWindowDragWithEvent(&event);
    }
}
