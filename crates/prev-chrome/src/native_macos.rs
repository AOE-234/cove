//! AppKit menu items and file URLs shared by the File submenus.

#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit Objective-C FFI for native menus, dialogs, and window helpers"
)]

use std::path::Path;

use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem, NSWindow};
use objc2_foundation::{NSInteger, NSString, NSURL};
use raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

/// A file URL for `path` from its bytes, so names that are not UTF-8 work.
pub(crate) fn file_url(path: &Path) -> Option<Retained<NSURL>> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a NUL-terminated path that outlives the call.
    let url = unsafe {
        NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
            std::ptr::NonNull::new(bytes.as_ptr().cast_mut())?,
            false,
            None,
        )
    };
    Some(url)
}

/// Shows `item`'s icon on macOS 27 and later, whose menus hide images an
/// app does not ask to show (`preferredImageVisibility`, `.visible`);
/// earlier versions show them anyway.
pub(crate) fn show_image(item: &NSMenuItem) {
    let setter = sel!(setPreferredImageVisibility:);
    if item.respondsToSelector(setter) {
        const VISIBLE: NSInteger = 1;
        // SAFETY: the item answers the selector, which takes an NSInteger.
        let _: () = unsafe { msg_send![item, setPreferredImageVisibility: VISIBLE] };
    }
}

/// The window the reader is working in, for a file panel to hang from.
pub(crate) struct FrontWindow {
    /// Held so that `view`, its content view, stays.
    _window: Retained<NSWindow>,
    view: std::ptr::NonNull<std::ffi::c_void>,
}

// SAFETY: made on the main thread. Elsewhere it is only passed on to the file
// panel, which goes back to the main thread to use it.
unsafe impl Send for FrontWindow {}

impl FrontWindow {
    /// `None` away from the main thread, as in tests.
    pub(crate) fn now() -> Option<Self> {
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        let window = app.mainWindow().or_else(|| app.keyWindow())?;
        let view = std::ptr::NonNull::from(&*window.contentView()?).cast();
        Some(Self {
            _window: window,
            view,
        })
    }
}

impl HasWindowHandle for FrontWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the window held keeps its content view.
        Ok(unsafe { WindowHandle::borrow_raw(AppKitWindowHandle::new(self.view).into()) })
    }
}

impl HasDisplayHandle for FrontWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

pub(crate) fn menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<objc2::runtime::Sel>,
) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::new(),
        )
    }
}

/// File follows the application menu in the installed menu bar.
pub fn file_menu(mtm: MainThreadMarker) -> Option<Retained<NSMenu>> {
    NSApplication::sharedApplication(mtm)
        .mainMenu()?
        .itemAtIndex(1)?
        .submenu()
}
