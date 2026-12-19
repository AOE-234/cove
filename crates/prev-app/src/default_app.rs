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

/// What changing the default did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// macOS: the change was asked for; the system asks the user to
    /// confirm each type.
    Asked,
}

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

/// Makes prev the default app. Blocks briefly; run it off the interface
/// thread.
pub async fn make_default() -> Result<Outcome, Failure> {
    platform::make_default().await
}

/// How many of the file types prev opens now; `None` when that cannot be
/// told, such as for a Mac build not run from an app bundle.
pub async fn status() -> Option<Status> {
    platform::status()
}

/// Makes this prev the default wherever prev under its old app ID was,
/// once that one is gone, so a choice made before the ID changed carries
/// over. Blocks briefly; run it off the interface thread.
pub async fn move_old_defaults() {
    platform::move_old_defaults().await;
}

mod platform {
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
    pub const TYPES: &[&str] = &[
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

    pub async fn make_default() -> Result<Outcome, Failure> {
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
            _ => Ok(Outcome::Asked),
        }
    }

    pub fn status() -> Option<Status> {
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
    /// folder keeps a user who said no from being asked again.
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
        if marker.exists() || installed(&old) {
            return;
        }
        for identifier in TYPES {
            if handler(identifier).is_some_and(|name| name.eq_ignore_ascii_case(&old)) {
                set_handler(identifier, &bundle);
            }
        }
        if let Some(parent) = marker.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = prev_store::atomic::write(&marker, b"");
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
