//! The language the user types in, from Windows' input language, which sets
//! the side an empty text field starts on. Once a field has text it follows
//! the text's own direction instead (see [`crate::dir::input_align`]).

static INTERFACE_THREAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Notes the thread the interface runs on: Windows keeps an input
/// language for each thread. Call it from `main`.
#[allow(unsafe_code, reason = "Asks Windows which thread this is")]
pub fn remember_interface_thread() {
    // SAFETY: a plain query of the calling thread.
    let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    INTERFACE_THREAD.store(thread, std::sync::atomic::Ordering::Relaxed);
}

/// The language of the keyboard layout in use, from its identifier.
#[allow(unsafe_code, reason = "Asks Windows for the keyboard's language")]
pub fn keyboard_right_to_left() -> Option<bool> {
    use windows::Win32::Globalization::LCIDToLocaleName;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;

    let thread = INTERFACE_THREAD.load(std::sync::atomic::Ordering::Relaxed);
    let mut name = [0u16; 85];
    // SAFETY: plain queries; the buffer is given with its size. The low
    // word of the layout's handle is its language.
    let written = unsafe {
        let layout = GetKeyboardLayout(thread).0 as usize;
        LCIDToLocaleName((layout & 0xffff) as u32, Some(&mut name), 0)
    };
    let length = usize::try_from(written).ok()?.checked_sub(1)?;
    Some(language_is_right_to_left(&String::from_utf16_lossy(
        &name[..length],
    )))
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
