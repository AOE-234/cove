//! Mac alerts for a change that stopped partway.

use std::path::Path;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn};
use objc2_foundation::NSString;
use prev_pdf::worker::RenameMove;

fn alert(title: &str, detail: &str) -> Option<Retained<NSAlert>> {
    let alert = NSAlert::new(MainThreadMarker::new()?);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(detail));
    Some(alert)
}

pub fn clear_failed(error: &std::io::Error) {
    if !cfg!(any(test, feature = "test-support"))
        && let Some(alert) = alert(
            "Cove couldn’t clear all recent files and reading places.",
            &error.to_string(),
        )
    {
        alert.runModal();
    }
}

/// The original is still at its staging name. Keep the location available
/// in the error even if the reader dismisses the Finder offer.
pub fn recovery_notice(path: &Path) -> String {
    let message = format!(
        "Both names are taken. Your original is here\n{}",
        path.display()
    );
    if !cfg!(any(test, feature = "test-support"))
        && let Some(alert) = alert("Cove couldn’t finish renaming this file.", &message)
    {
        alert.addButtonWithTitle(&NSString::from_str("Show in Finder"));
        alert.addButtonWithTitle(&NSString::from_str("Close"));
        if alert.runModal() == NSAlertFirstButtonReturn {
            crate::recents_macos::reveal(path);
        }
    }
    message
}

/// What to tell the reader about a rename that did not go through.
pub fn rename_problem(result: RenameMove) -> Option<String> {
    match result {
        RenameMove::Moved { .. } => None,
        RenameMove::Recovery(path) => Some(recovery_notice(&path)),
        RenameMove::Stopped(error) | RenameMove::Refused(error) => Some(error),
    }
}
