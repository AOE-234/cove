//! Text being composed, as Japanese, Chinese and Korean are typed.

use std::ptr;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Globalization::HIMC;
use windows_sys::Win32::UI::Input::Ime::{
    ATTR_TARGET_CONVERTED, ATTR_TARGET_NOTCONVERTED, CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT,
    COMPOSITIONFORM, GCS_COMPATTR, GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, IACE_CHILDREN,
    IACE_DEFAULT, ImmAssociateContextEx, ImmGetCompositionStringW, ImmGetContext,
    ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
};

/// What Windows keeps of the text composed in a window.
pub(crate) struct ImeContext {
    window: HWND,
    context: HIMC,
}

impl ImeContext {
    pub fn of(window: HWND) -> Self {
        // SAFETY: given back when this is dropped. Without one it is zero,
        // which every call below refuses.
        let context = unsafe { ImmGetContext(window) };
        Self { window, context }
    }

    /// The text so far, and the part of it that is being chosen or where the
    /// caret is in it, in bytes.
    pub fn composing(&self) -> Option<(String, Option<(usize, usize)>)> {
        let text = self.text(GCS_COMPSTR)?;
        let mut kinds = Vec::new();
        self.read(GCS_COMPATTR, &mut kinds);
        // SAFETY: takes numbers, and writes nothing.
        let caret =
            unsafe { ImmGetCompositionStringW(self.context, GCS_CURSORPOS, ptr::null_mut(), 0) };
        let part = part(&text, &kinds, usize::try_from(caret).ok());
        Some((String::from_utf16_lossy(&text), part))
    }

    /// The finished text, if there is any.
    pub fn finished(&self) -> Option<String> {
        let text = self.text(GCS_RESULTSTR)?;
        (!text.is_empty()).then(|| String::from_utf16_lossy(&text))
    }

    fn text(&self, which: u32) -> Option<Vec<u16>> {
        let mut text = Vec::new();
        self.read(which, &mut text).then_some(text)
    }

    /// Fills `list` with what Windows has, counted in bytes there.
    fn read<T: Copy + Default>(&self, which: u32, list: &mut Vec<T>) -> bool {
        // SAFETY: asked first how much there is, and given as much room.
        unsafe {
            let size = ImmGetCompositionStringW(self.context, which, ptr::null_mut(), 0);
            let Ok(count) = usize::try_from(size) else {
                return false;
            };
            list.resize(count / size_of::<T>(), T::default());
            let bytes = size_of_val(list.as_slice()) as u32;
            let room = list.as_mut_ptr().cast();
            bytes == 0 || ImmGetCompositionStringW(self.context, which, room, bytes) >= 0
        }
    }

    /// Windows' list of suggestions keeps clear of this part of the window,
    /// in pixels.
    pub fn keep_clear(&self, area: RECT) {
        let suggestions = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_EXCLUDE,
            ptCurrentPos: POINT {
                x: area.left,
                y: area.top,
            },
            rcArea: area,
        };
        let text = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT {
                x: area.left,
                y: area.bottom,
            },
            rcArea: area,
        };
        // SAFETY: records to read.
        unsafe {
            ImmSetCompositionWindow(self.context, &text);
            ImmSetCandidateWindow(self.context, &suggestions);
        }
    }

    /// Whether text can be composed in the window. Where it cannot, each key
    /// is a key, for shortcuts.
    pub fn allow(window: HWND, allowed: bool) {
        let how = if allowed { IACE_DEFAULT } else { IACE_CHILDREN };
        // SAFETY: takes numbers.
        unsafe { ImmAssociateContextEx(window, 0, how) };
    }
}

impl Drop for ImeContext {
    fn drop(&mut self) {
        // SAFETY: got from Windows for this window.
        unsafe { ImmReleaseContext(self.window, self.context) };
    }
}

/// The part being chosen, or else the caret, in bytes of the text. `kinds`
/// says of each UTF-16 unit what it is, and `caret` counts them.
fn part(text: &[u16], kinds: &[u8], caret: Option<usize>) -> Option<(usize, usize)> {
    let bytes = |units: usize| {
        let units = &text[..units.min(text.len())];
        char::decode_utf16(units.iter().copied())
            .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER).len_utf8())
            .sum()
    };
    let chosen = |kind: &u8| {
        matches!(
            u32::from(*kind),
            ATTR_TARGET_CONVERTED | ATTR_TARGET_NOTCONVERTED
        )
    };
    if let Some(start) = kinds.iter().position(chosen) {
        let count = kinds[start..]
            .iter()
            .take_while(|kind| chosen(kind))
            .count();
        return Some((bytes(start), bytes(start + count)));
    }
    caret.map(|caret| (bytes(caret), bytes(caret)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_being_chosen_is_counted_in_bytes() {
        const PLAIN: u8 = 0;
        const CHOSEN: u8 = ATTR_TARGET_CONVERTED as u8;
        let text: Vec<u16> = "\u{65e5}\u{672c}\u{1f600}a".encode_utf16().collect();
        assert_eq!(text.len(), 5);
        let kinds = [PLAIN, CHOSEN, CHOSEN, CHOSEN, PLAIN];
        assert_eq!(part(&text, &kinds, Some(0)), Some((3, 10)));
        assert_eq!(part(&text, &[CHOSEN; 5], None), Some((0, 11)));
        // Nothing is chosen: the caret, after the four units before the "a".
        assert_eq!(part(&text, &[PLAIN; 5], Some(4)), Some((10, 10)));
        assert_eq!(part(&text, &[], Some(9)), Some((11, 11)));
        assert_eq!(part(&text, &[], None), None);
        assert_eq!(part(&[], &[], Some(0)), Some((0, 0)));
    }
}
