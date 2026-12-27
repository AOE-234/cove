//! Makes prev macOS's default app for the common file types it opens,
//! through Launch Services. macOS asks the user to confirm each one, so
//! rarer types are left to Finder's Get Info.
//!
//! `status` tells how many of those types prev opens now, and
//! `move_old_defaults` hands this prev the defaults given to prev under
//! its old bundle identifier prefix (`run.prev`).

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2_foundation::{NSBundle, NSString};

/// Why prev could not become the default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// macOS: prev is not running from Cove.app.
    NoBundle,
    Other(String),
}

/// How many of the file types the button covers prev opens now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub set: usize,
    pub total: usize,
}

pub use launch_services::{make_default, move_old_defaults, status};

mod launch_services {
    #![allow(
        unsafe_code,
        reason = "Calls macOS LaunchServices / NSWorkspace Objective-C APIs to query and set default viewer"
    )]

    use super::*;

    type CFStringRef = *const c_void;

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSSetDefaultRoleHandlerForContentType(
            content_type: CFStringRef,
            role: u32,
            bundle_id: CFStringRef,
        ) -> i32;
        fn LSCopyDefaultRoleHandlerForContentType(
            content_type: CFStringRef,
            role: u32,
        ) -> CFStringRef;
        fn LSCopyApplicationURLsForBundleIdentifier(
            bundle_id: CFStringRef,
            error: *mut *const c_void,
        ) -> *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
        fn CFArrayGetCount(array: *const c_void) -> isize;
    }

    /// The bundle identifier used before the Mac app became Cove,
    /// and Cove's bundle identifier prefix now.
    const OLD_PREFIX: &str = "run.prev";
    const NEW_PREFIX: &str = "io.github.aoe234.cove";

    /// Every role: viewing and editing.
    const ROLES_ALL: u32 = 0xFFFF_FFFF;

    /// The content types the button asks for: PDF and the usual photo
    /// formats. macOS asks the user about each, so the list stays short.
    const TYPES: &[&str] = &[
        "com.adobe.pdf",
        "public.png",
        "public.jpeg",
        "public.heic",
        "com.compuserve.gif",
        "public.tiff",
        "org.webmproject.webp",
        "public.avif",
    ];

    fn bundle() -> Option<Retained<NSString>> {
        NSBundle::mainBundle().bundleIdentifier()
    }

    /// Launch Services asks for confirmation separately for each file type.
    pub async fn make_default() -> Result<(), Failure> {
        let Some(bundle) = bundle() else {
            return Err(Failure::NoBundle);
        };
        let mut asked = 0;
        let mut last_error = None;
        for identifier in TYPES {
            let status = set_handler(identifier, &bundle);
            if status == 0 {
                asked += 1;
            } else {
                last_error = Some(status);
            }
        }
        match (asked, last_error) {
            (0, Some(status)) => Err(Failure::Other(format!("Launch Services error {status}"))),
            _ => Ok(()),
        }
    }

    pub async fn status() -> Option<Status> {
        let bundle = bundle()?.to_string();
        let set = TYPES
            .iter()
            .filter(|identifier| {
                handler(identifier).is_some_and(|name| name.eq_ignore_ascii_case(&bundle))
            })
            .count();
        Some(Status {
            set,
            total: TYPES.len(),
        })
    }

    /// Asks for this prev as the default for the types prev under its old
    /// bundle identifier opened, once that app is gone. macOS asks the user
    /// to confirm each, so this asks only once: a marker in prev's state
    /// folder keeps a user who said no from being asked again. It names the
    /// types macOS refused to change, which are tried again next time.
    pub async fn move_old_defaults() {
        let Some(bundle) = bundle() else {
            return;
        };
        let Some(old) = bundle
            .to_string()
            .strip_prefix(NEW_PREFIX)
            .map(|rest| format!("{OLD_PREFIX}{rest}"))
        else {
            return;
        };
        let Some(marker) =
            prev_store::paths::state_dir().map(|dir| dir.join("default-app-moved-cove"))
        else {
            return;
        };
        if !installed(&old) {
            move_types(&marker, &old, handler, |identifier| {
                set_handler(identifier, &bundle)
            });
        }
    }

    pub(super) fn move_types(
        marker: &std::path::Path,
        old: &str,
        handler: impl Fn(&str) -> Option<String>,
        mut set: impl FnMut(&str) -> i32,
    ) {
        let refused = match std::fs::read_to_string(marker) {
            Ok(refused) if refused.is_empty() => return,
            Ok(refused) => Some(refused),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return,
        };
        let refused: Vec<&str> = TYPES
            .iter()
            .copied()
            .filter(|&identifier| {
                refused
                    .as_ref()
                    .is_none_or(|refused| refused.lines().any(|line| line == identifier))
                    && handler(identifier).is_some_and(|name| name.eq_ignore_ascii_case(old))
                    && set(identifier) != 0
            })
            .collect();
        if let Some(parent) = marker.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = prev_store::atomic::write(marker, refused.join("\n").as_bytes());
    }

    /// The bundle identifier of the default app for a content type.
    fn handler(identifier: &str) -> Option<String> {
        let content_type = NSString::from_str(identifier);
        // SAFETY: a live NSString is a CFString; the result is owned,
        // copied, then released.
        let handler = unsafe {
            LSCopyDefaultRoleHandlerForContentType((&raw const *content_type).cast(), ROLES_ALL)
        };
        if handler.is_null() {
            return None;
        }
        let name = unsafe { &*handler.cast::<NSString>() }.to_string();
        unsafe { CFRelease(handler) };
        Some(name)
    }

    /// Makes `bundle` the default app for a content type, which macOS asks
    /// the user to confirm; Launch Services' status, 0 when asked.
    fn set_handler(identifier: &str, bundle: &NSString) -> i32 {
        let content_type = NSString::from_str(identifier);
        // SAFETY: both strings are live NSStrings, which are CFStrings.
        unsafe {
            LSSetDefaultRoleHandlerForContentType(
                (&raw const *content_type).cast(),
                ROLES_ALL,
                (&raw const *bundle).cast(),
            )
        }
    }

    /// Whether any app with this bundle identifier is installed.
    fn installed(bundle: &str) -> bool {
        let bundle = NSString::from_str(bundle);
        // SAFETY: a live NSString is a CFString; the array, when there is
        // one, is owned, counted, then released.
        unsafe {
            let urls = LSCopyApplicationURLsForBundleIdentifier(
                (&raw const *bundle).cast(),
                std::ptr::null_mut(),
            );
            if urls.is_null() {
                return false;
            }
            let count = CFArrayGetCount(urls);
            CFRelease(urls);
            count > 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::launch_services::move_types;
    use std::cell::RefCell;

    #[test]
    fn a_refused_type_is_tried_again_and_a_later_choice_is_kept() {
        const OLD: &str = "run.prev";
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("moved");
        let mut pdf_app = OLD;
        for (refusal, chosen, wanted) in [
            (-54, OLD, &["com.adobe.pdf", "public.png"][..]),
            (-54, OLD, &["com.adobe.pdf"]),
            (0, "com.apple.Preview", &[]),
            (0, OLD, &[]),
        ] {
            pdf_app = if chosen == OLD { pdf_app } else { chosen };
            let asked = RefCell::new(Vec::new());
            let owner = |kind: &str| match kind {
                "com.adobe.pdf" => Some(pdf_app.to_owned()),
                "public.png" => Some("RUN.prev".to_owned()),
                _ => Some("com.apple.Preview".to_owned()),
            };
            move_types(&marker, OLD, owner, |kind| {
                asked.borrow_mut().push(kind.to_owned());
                if kind == "com.adobe.pdf" { refusal } else { 0 }
            });
            assert_eq!(asked.into_inner(), wanted);
        }
    }
}
