//! The language the user types in, which sets the side an empty text
//! field starts on, from the macOS keyboard input source. Once a field
//! has text it follows the text's own direction instead (see
//! [`crate::dir::input_align`]).

/// The first language of the keyboard input source in use, from the
/// Text Input Sources API, which must be asked on the main thread.
#[allow(
    unsafe_code,
    reason = "Calls macOS Carbon Text Input Source C FFI to detect RTL keyboard layouts"
)]
pub fn keyboard_right_to_left() -> Option<bool> {
    use std::ffi::{c_char, c_void};

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn TISCopyCurrentKeyboardInputSource() -> *const c_void;
        fn TISGetInputSourceProperty(source: *const c_void, key: *const c_void) -> *const c_void;
        static kTISPropertyInputSourceLanguages: *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
        fn CFStringGetCString(
            string: *const c_void,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(object: *const c_void);
    }
    unsafe extern "C" {
        fn pthread_main_np() -> i32;
        static _dispatch_main_q: c_void;
        fn dispatch_sync_f(
            queue: *const c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }
    const UTF8: u32 = 0x0800_0100;

    extern "C" fn first_language(context: *mut c_void) {
        // SAFETY: `context` is the `Option<String>` below, alive while
        // `dispatch_sync_f` waits; the source is released after use, and
        // the property and its strings belong to it.
        unsafe {
            let result = &mut *context.cast::<Option<String>>();
            let source = TISCopyCurrentKeyboardInputSource();
            if source.is_null() {
                return;
            }
            let languages = TISGetInputSourceProperty(source, kTISPropertyInputSourceLanguages);
            if !languages.is_null() && CFArrayGetCount(languages) > 0 {
                let language = CFArrayGetValueAtIndex(languages, 0);
                let mut buffer = [0 as c_char; 64];
                if CFStringGetCString(language, buffer.as_mut_ptr(), buffer.len() as isize, UTF8)
                    != 0
                {
                    *result = Some(
                        std::ffi::CStr::from_ptr(buffer.as_ptr())
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
            CFRelease(source);
        }
    }

    let mut language: Option<String> = None;
    // SAFETY: the main queue outlives the call, which waits for the work.
    unsafe {
        if pthread_main_np() != 0 {
            first_language((&raw mut language).cast());
        } else {
            dispatch_sync_f(
                (&raw const _dispatch_main_q).cast(),
                (&raw mut language).cast(),
                first_language,
            );
        }
    }
    language.map(|tag| language_is_right_to_left(&tag))
}

/// Whether the language a tag such as `he` or `ar-EG` names is written
/// right to left.
pub fn language_is_right_to_left(tag: &str) -> bool {
    const RIGHT_TO_LEFT: [&str; 14] = [
        "ar", "arc", "ckb", "dv", "fa", "he", "iw", "ks", "ps", "sd", "syr", "ug", "ur", "yi",
    ];
    let primary = tag.split(['-', '_']).next().unwrap_or_default();
    RIGHT_TO_LEFT.contains(&primary.to_ascii_lowercase().as_str())
}

/// The keyboard's direction each time it changes, starting with the
/// current one, for `Subscription::run`.
pub fn keyboard_changes() -> impl iced::futures::Stream<Item = Option<bool>> {
    crate::notifications::keyboard()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_to_left_languages_are_known_by_tag() {
        for tag in ["ar", "fa", "he", "ur", "yi", "ps", "ar-EG", "he_IL"] {
            assert!(language_is_right_to_left(tag), "{tag}");
        }
        for tag in ["en", "ru", "zh", "ja", "pt-BR", "", "not a tag"] {
            assert!(!language_is_right_to_left(tag), "{tag}");
        }
    }
}
