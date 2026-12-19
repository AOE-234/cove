//! AppKit menu items and file URLs shared by the File submenus.

#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit Objective-C FFI for native menus, dialogs, and window helpers"
)]

use std::path::Path;

use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{NSInteger, NSString, NSURL};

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
