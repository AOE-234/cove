//! The warning before Cove moves files to the Trash: a sheet
//! on the window it was asked from, with Cancel as the default button and
//! a "Don't ask again" box; and the note that says which files stayed
//! where they were. Public builds also ask before the ↻ on Start restarts
//! to update, with the same sheet.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSButton, NSControlStateValueOn, NSEvent,
    NSEventMask, NSView,
};
use objc2_foundation::NSString;
use raw_window_handle::{RawWindowHandle, WindowHandle};

/// The Escape key's code.
const ESCAPE: u16 = 53;

/// The words of the warning.
pub struct Question {
    pub title: String,
    pub detail: String,
    pub confirm: String,
    pub cancel: String,
    /// The "Don't ask again" box's words, when it has one.
    pub dont_ask: Option<String>,
    /// The confirm button is destructive and Return means Cancel. When
    /// false, Return confirms.
    pub risky: bool,
}

/// `question` as an alert, not yet shown, and its Cancel button.
pub fn alert(
    mtm: MainThreadMarker,
    question: &Question,
) -> (Retained<NSAlert>, Retained<NSButton>) {
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str(&question.title));
    alert.setInformativeText(&NSString::from_str(&question.detail));
    let confirm = alert.addButtonWithTitle(&NSString::from_str(&question.confirm));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(&question.cancel));
    if question.risky {
        // Return and Escape both mean Cancel: nothing goes to the Trash by
        // pressing Return out of habit. Return is Cancel's key, as the
        // sheet's default button; a button holds one key, so [`ask`]
        // watches for Escape while the sheet is up.
        confirm.setHasDestructiveAction(true);
        confirm.setKeyEquivalent(&NSString::from_str(""));
        cancel.setKeyEquivalent(&NSString::from_str("\r"));
        alert.window().setDefaultButtonCell(
            cancel
                .cell()
                .and_then(|cell| cell.downcast().ok())
                .as_deref(),
        );
    }
    if let Some(words) = &question.dont_ask {
        alert.setShowsSuppressionButton(true);
        if let Some(suppression) = alert.suppressionButton() {
            suppression.setTitle(&NSString::from_str(words));
        }
    }
    (alert, cancel)
}

/// Shows `question` as a sheet on `owner`'s window. `answer` hears, once,
/// whether the person chose to move the files and whether they ticked
/// "Don't ask again". Gives false, and calls nothing, when there is no
/// window to show it on.
pub fn ask(
    owner: WindowHandle<'_>,
    question: &Question,
    answer: impl Fn(bool, bool) + 'static,
) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let RawWindowHandle::AppKit(handle) = owner.as_raw() else {
        return false;
    };
    // SAFETY: the handle is the live content view of an open window; the
    // runtime gives it only while the window exists, on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(window) = view.window() else {
        return false;
    };
    let (alert, cancel) = alert(mtm, question);
    let sheet = alert.window();
    let escape = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor a live event on the main thread.
        let key = unsafe { event.as_ref() };
        if key.keyCode() == ESCAPE && key.window(mtm).is_some_and(|window| window == sheet) {
            // SAFETY: a click on the sheet's own Cancel button, with no
            // sender, on the main thread.
            unsafe { cancel.performClick(None) };
            return std::ptr::null_mut();
        }
        event.as_ptr()
    });
    // SAFETY: the block returns the event it was given or null, as AppKit
    // requires; the monitor is removed when the sheet ends.
    let monitor: Rc<RefCell<Option<Retained<AnyObject>>>> = Rc::new(RefCell::new(unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &escape)
    }));
    let shown: Retained<NSAlert> = alert.clone();
    let handler = block2::RcBlock::new(move |response: isize| {
        if let Some(watching) = monitor.borrow_mut().take() {
            // SAFETY: the object is the monitor AppKit gave for this sheet.
            unsafe { NSEvent::removeMonitor(&watching) };
        }
        let confirmed = response == NSAlertFirstButtonReturn;
        let dont_ask = shown
            .suppressionButton()
            .is_some_and(|button| button.state() == NSControlStateValueOn);
        answer(confirmed, dont_ask);
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&handler));
    true
}

/// Says which files stayed where they were, and why.
pub fn tell(title: &str, detail: &str, ok: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(detail));
    alert.addButtonWithTitle(&NSString::from_str(ok));
    alert.runModal();
}
