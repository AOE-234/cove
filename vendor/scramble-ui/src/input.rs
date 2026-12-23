//! The language the user types in, which sets the side an empty text
//! field starts on, from the macOS keyboard input source. Once a field
//! has text it follows the text's own direction instead (see
//! [`crate::dir::input_align`]).

/// Whether the first language of the keyboard input source in use is written
/// right to left, from the Text Input Sources API, which must be asked on the
/// main thread.
#[allow(
    unsafe_code,
    reason = "Calls macOS Carbon Text Input Source C FFI to detect RTL keyboard layouts"
)]
pub(crate) fn keyboard_right_to_left() -> Option<bool> {
    use std::ffi::{CStr, c_char, c_void};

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
    const UTF8: u32 = 0x0800_0100;

    let mut right_to_left = None;
    // SAFETY: the source is released after use, and the property and its
    // strings belong to it.
    unsafe {
        let source = TISCopyCurrentKeyboardInputSource();
        if source.is_null() {
            return None;
        }
        let languages = TISGetInputSourceProperty(source, kTISPropertyInputSourceLanguages);
        if !languages.is_null() && CFArrayGetCount(languages) > 0 {
            let language = CFArrayGetValueAtIndex(languages, 0);
            let mut buffer = [0 as c_char; 64];
            if CFStringGetCString(language, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) != 0 {
                let tag = CStr::from_ptr(buffer.as_ptr()).to_string_lossy();
                right_to_left = Some(language_is_right_to_left(&tag));
            }
        }
        CFRelease(source);
    }
    right_to_left
}

/// Whether the language a tag such as `he` or `ar-EG` names is written
/// right to left.
fn language_is_right_to_left(tag: &str) -> bool {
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
