//! What each key gives in the keyboard layouts in use, and which modifiers
//! are held.

use std::cell::RefCell;
use std::collections::HashMap;

use iced_core::keyboard::key::{Code, Named, Physical};
use iced_core::keyboard::{Key, Modifiers};
use windows_sys::Win32::System::SystemServices::{LANG_JAPANESE, LANG_KOREAN};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::TextServices::HKL;

use crate::keyboard::physical_key;

/// Modifiers that change what a key types, one bit each.
pub(crate) type Held = u8;
const SHIFT: Held = 1 << 0;
pub(crate) const CONTROL: Held = 1 << 1;
const ALT: Held = 1 << 2;
const CAPS_LOCK: Held = 1 << 3;
const EVERY_HELD: usize = 1 << 4;

const DOWN: u8 = 0x80;
const TURNED_ON: u8 = 0x01;

/// Those down in Windows' list of all keys.
pub(crate) fn held(keys: &[u8; 256]) -> Held {
    let any = |list: [VIRTUAL_KEY; 3]| list.iter().any(|key| keys[usize::from(*key)] & DOWN != 0);
    let mut held = 0;
    if any([VK_SHIFT, VK_LSHIFT, VK_RSHIFT]) {
        held |= SHIFT;
    }
    if any([VK_CONTROL, VK_LCONTROL, VK_RCONTROL]) {
        held |= CONTROL;
    }
    if any([VK_MENU, VK_LMENU, VK_RMENU]) {
        held |= ALT;
    }
    if keys[usize::from(VK_CAPITAL)] & TURNED_ON != 0 {
        held |= CAPS_LOCK;
    }
    held
}

/// Such a list with only these down.
fn keys_with(held: Held) -> [u8; 256] {
    let mut keys = [0; 256];
    for (bit, key, on) in [
        (SHIFT, VK_SHIFT, DOWN),
        (CONTROL, VK_CONTROL, DOWN),
        (ALT, VK_MENU, DOWN),
        (CAPS_LOCK, VK_CAPITAL, TURNED_ON),
    ] {
        if held & bit != 0 {
            keys[usize::from(key)] = on;
        }
    }
    keys
}

/// Ctrl types nothing, but Ctrl with Alt is AltGr, which does.
pub(crate) fn without_control(held: Held) -> Held {
    if held & ALT == 0 {
        held & !CONTROL
    } else {
        held
    }
}

/// What a key gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Gives {
    Key(Key),
    /// An accent that waits for a letter, as a character of its own.
    Accent(Option<char>),
}

pub(crate) struct Layout {
    pub hkl: HKL,
    /// Whether the right Alt key is AltGr.
    pub has_alt_graph: bool,
    /// The keys of the number pad while Num Lock is on, as the layout has
    /// them: some have a comma where others have a point.
    numbers: HashMap<VIRTUAL_KEY, Key>,
    /// The same keys while it is off, such as Home and the arrows.
    arrows: HashMap<VIRTUAL_KEY, Key>,
    /// All others, for each combination of modifiers. Asked of Windows
    /// beforehand: asking it as a key is pressed would take away an accent
    /// typed before.
    keys: [HashMap<Code, Gives>; EVERY_HELD],
}

/// The keys of the number pad, and what each is while Num Lock is on.
const NUMBER_PAD: [(Code, VIRTUAL_KEY); 16] = [
    (Code::Numpad0, VK_NUMPAD0),
    (Code::Numpad1, VK_NUMPAD1),
    (Code::Numpad2, VK_NUMPAD2),
    (Code::Numpad3, VK_NUMPAD3),
    (Code::Numpad4, VK_NUMPAD4),
    (Code::Numpad5, VK_NUMPAD5),
    (Code::Numpad6, VK_NUMPAD6),
    (Code::Numpad7, VK_NUMPAD7),
    (Code::Numpad8, VK_NUMPAD8),
    (Code::Numpad9, VK_NUMPAD9),
    (Code::NumpadMultiply, VK_MULTIPLY),
    (Code::NumpadAdd, VK_ADD),
    (Code::NumpadComma, VK_SEPARATOR),
    (Code::NumpadSubtract, VK_SUBTRACT),
    (Code::NumpadDecimal, VK_DECIMAL),
    (Code::NumpadDivide, VK_DIVIDE),
];

impl Layout {
    fn new(hkl: HKL) -> Self {
        let scancode = |vkey: VIRTUAL_KEY| {
            // SAFETY: takes numbers.
            unsafe { MapVirtualKeyExW(vkey.into(), MAPVK_VK_TO_VSC_EX, hkl) as u16 }
        };

        let mut arrows = HashMap::new();
        // Each key there is: what Windows calls it, its scancode, its place
        // on the keyboard, and what it is in every layout.
        let mut every = Vec::new();
        for vkey in 0..256 {
            let scancode = scancode(vkey);
            let Physical::Code(code) = physical_key(scancode) else {
                continue;
            };
            let named = named(vkey, hkl, false);
            // Windows gives the place of such a key as if Num Lock were off.
            if let Some((_, number)) = NUMBER_PAD.iter().find(|(pad, _)| *pad == code)
                && let Some(named) = named
            {
                arrows.insert(*number, Key::Named(named));
            }
            every.push((vkey, scancode, code, named));
        }

        let mut numbers = HashMap::new();
        for (_, vkey) in NUMBER_PAD {
            if let Some(Gives::Key(key)) = types(&keys_with(0), vkey, scancode(vkey), hkl) {
                numbers.insert(vkey, key);
            }
        }

        let mut has_alt_graph = false;
        let mut keys: [HashMap<Code, Gives>; EVERY_HELD] = Default::default();
        for held in 0..EVERY_HELD {
            let down = keys_with(held as Held);
            let mut found = HashMap::with_capacity(every.len());
            for &(vkey, scancode, code, named) in &every {
                let gives = if let Some(named) = named {
                    Gives::Key(Key::Named(named))
                } else if let Some(gives) = types(&down, vkey, scancode, hkl) {
                    gives
                } else if code == Code::NumpadDivide && held as Held & (CONTROL | ALT) == 0 {
                    // Windows does not say this one.
                    Gives::Key(Key::Character("/".into()))
                } else {
                    Gives::Key(Key::Unidentified)
                };
                // A key that types something else with Ctrl and Alt means
                // that there is an AltGr.
                if !has_alt_graph
                    && held as Held == CONTROL | ALT
                    && let Gives::Key(Key::Character(with)) = &gives
                    && let Some(Gives::Key(Key::Character(without))) = keys[0].get(&code)
                {
                    has_alt_graph = with != without;
                }
                found.insert(code, gives);
            }
            keys[held] = found;
        }
        if has_alt_graph {
            for keys in &mut keys {
                if let Some(gives) = keys.get_mut(&Code::AltRight) {
                    *gives = Gives::Key(Key::Named(Named::AltGraph));
                }
            }
        }
        Self {
            hkl,
            has_alt_graph,
            numbers,
            arrows,
            keys,
        }
    }

    pub fn gives(
        &self,
        held: Held,
        num_lock: bool,
        vkey: VIRTUAL_KEY,
        physical_key: Physical,
    ) -> Gives {
        // What Windows calls the key says most: asked for the place of the
        // left arrow, it gives the one on the number pad. Only for Alt it
        // does not say which.
        if vkey != VK_MENU
            && let Some(named) = named(vkey, self.hkl, self.has_alt_graph)
        {
            return Gives::Key(Key::Named(named));
        }
        let pad = if num_lock {
            &self.numbers
        } else {
            &self.arrows
        };
        if let Some(key) = pad.get(&vkey) {
            return Gives::Key(key.clone());
        }
        match physical_key {
            Physical::Code(code) => self.keys[usize::from(held)].get(&code).cloned(),
            Physical::Unidentified(_) => None,
        }
        .unwrap_or(Gives::Key(Key::Unidentified))
    }
}

/// Works with the layout in use now.
pub(crate) fn with<T>(work: impl FnOnce(&Layout) -> T) -> T {
    thread_local! {
        static LAYOUTS: RefCell<HashMap<HKL, Layout>> = RefCell::default();
    }
    // SAFETY: takes a number: this thread.
    let hkl = unsafe { GetKeyboardLayout(0) };
    LAYOUTS.with_borrow_mut(|layouts| work(layouts.entry(hkl).or_insert_with(|| Layout::new(hkl))))
}

/// Learns the layout in use, if it is new, while no key is pressed: learning
/// takes away an accent that waits for its letter.
pub(crate) fn learn() {
    with(|_| ());
}

/// The modifiers held now. AltGr is none of them, though Windows takes it for
/// Ctrl and Alt.
pub(crate) fn modifiers() -> Modifiers {
    // SAFETY: takes a number. The top bit says that the key is down.
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.into()) } < 0;
    let alt_graph = down(VK_RMENU) && with(|layout| layout.has_alt_graph);
    let mut held = Modifiers::empty();
    held.set(Modifiers::SHIFT, down(VK_SHIFT));
    held.set(Modifiers::CTRL, down(VK_CONTROL) && !alt_graph);
    held.set(Modifiers::ALT, down(VK_MENU) && !alt_graph);
    held.set(Modifiers::LOGO, down(VK_LWIN) || down(VK_RWIN));
    held
}

/// What a key types with these keys down, or nothing.
fn types(keys: &[u8; 256], vkey: VIRTUAL_KEY, scancode: u16, hkl: HKL) -> Option<Gives> {
    let mut text = [0u16; 8];
    let mut ask = || {
        // SAFETY: as many keys as Windows reads, and room for as many
        // characters as given.
        unsafe {
            ToUnicodeEx(
                vkey.into(),
                scancode.into(),
                keys.as_ptr(),
                text.as_mut_ptr(),
                text.len() as i32,
                0,
                hkl,
            )
        }
    };
    let count = ask();
    // Below zero for an accent, which now waits for a letter. Asked again, it
    // comes by itself, and waits no more.
    let accent = count < 0;
    let count = if accent { ask() } else { count };
    let text = text.get(..usize::try_from(count).unwrap_or(0))?;
    let text = String::from_utf16(text)
        .ok()
        .filter(|text| !text.is_empty());
    if accent {
        Some(Gives::Accent(text.and_then(|text| text.chars().next())))
    } else {
        text.map(|text| Gives::Key(Key::Character(text.into())))
    }
}

/// The keys that type nothing, and those that type the same everywhere, as
/// <https://www.w3.org/TR/uievents-key/> names them.
fn named(vkey: VIRTUAL_KEY, hkl: HKL, has_alt_graph: bool) -> Option<Named> {
    let language = hkl as u32 & 0x3ff;
    let is_korean = language == LANG_KOREAN;
    let is_japanese = language == LANG_JAPANESE;
    Some(match vkey {
        VK_BACK => Named::Backspace,
        VK_TAB => Named::Tab,
        VK_CLEAR | VK_OEM_CLEAR => Named::Clear,
        VK_RETURN => Named::Enter,
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT => Named::Shift,
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL => Named::Control,
        VK_RMENU if has_alt_graph => Named::AltGraph,
        VK_MENU | VK_LMENU | VK_RMENU => Named::Alt,
        VK_LWIN | VK_RWIN => Named::Super,
        VK_PAUSE => Named::Pause,
        VK_CAPITAL => Named::CapsLock,
        // One number means a key of each language's own.
        VK_HANGUL if is_korean => Named::HangulMode,
        VK_KANA if is_japanese => Named::KanaMode,
        VK_JUNJA => Named::JunjaMode,
        VK_FINAL => Named::FinalMode,
        VK_HANJA if is_korean => Named::HanjaMode,
        VK_KANJI if is_japanese => Named::KanjiMode,
        VK_ESCAPE => Named::Escape,
        VK_CONVERT => Named::Convert,
        VK_NONCONVERT => Named::NonConvert,
        VK_ACCEPT => Named::Accept,
        VK_MODECHANGE => Named::ModeChange,
        VK_SPACE => Named::Space,
        VK_PRIOR => Named::PageUp,
        VK_NEXT => Named::PageDown,
        VK_END => Named::End,
        VK_HOME => Named::Home,
        VK_LEFT => Named::ArrowLeft,
        VK_UP => Named::ArrowUp,
        VK_RIGHT => Named::ArrowRight,
        VK_DOWN => Named::ArrowDown,
        VK_SELECT => Named::Select,
        VK_PRINT => Named::Print,
        VK_EXECUTE => Named::Execute,
        VK_SNAPSHOT => Named::PrintScreen,
        VK_INSERT => Named::Insert,
        VK_DELETE => Named::Delete,
        VK_HELP => Named::Help,
        VK_APPS => Named::ContextMenu,
        VK_SLEEP => Named::Standby,
        VK_F1 => Named::F1,
        VK_F2 => Named::F2,
        VK_F3 => Named::F3,
        VK_F4 => Named::F4,
        VK_F5 => Named::F5,
        VK_F6 => Named::F6,
        VK_F7 => Named::F7,
        VK_F8 => Named::F8,
        VK_F9 => Named::F9,
        VK_F10 => Named::F10,
        VK_F11 => Named::F11,
        VK_F12 => Named::F12,
        VK_F13 => Named::F13,
        VK_F14 => Named::F14,
        VK_F15 => Named::F15,
        VK_F16 => Named::F16,
        VK_F17 => Named::F17,
        VK_F18 => Named::F18,
        VK_F19 => Named::F19,
        VK_F20 => Named::F20,
        VK_F21 => Named::F21,
        VK_F22 => Named::F22,
        VK_F23 => Named::F23,
        VK_F24 => Named::F24,
        VK_NUMLOCK => Named::NumLock,
        VK_SCROLL => Named::ScrollLock,
        VK_BROWSER_BACK => Named::BrowserBack,
        VK_BROWSER_FORWARD => Named::BrowserForward,
        VK_BROWSER_REFRESH => Named::BrowserRefresh,
        VK_BROWSER_STOP => Named::BrowserStop,
        VK_BROWSER_SEARCH => Named::BrowserSearch,
        VK_BROWSER_FAVORITES => Named::BrowserFavorites,
        VK_BROWSER_HOME => Named::BrowserHome,
        VK_VOLUME_MUTE => Named::AudioVolumeMute,
        VK_VOLUME_DOWN => Named::AudioVolumeDown,
        VK_VOLUME_UP => Named::AudioVolumeUp,
        VK_MEDIA_NEXT_TRACK => Named::MediaTrackNext,
        VK_MEDIA_PREV_TRACK => Named::MediaTrackPrevious,
        VK_MEDIA_STOP => Named::MediaStop,
        VK_MEDIA_PLAY_PAUSE => Named::MediaPlayPause,
        VK_LAUNCH_MAIL => Named::LaunchMail,
        VK_LAUNCH_MEDIA_SELECT => Named::LaunchMediaPlayer,
        VK_LAUNCH_APP1 => Named::LaunchApplication1,
        VK_LAUNCH_APP2 => Named::LaunchApplication2,
        VK_PROCESSKEY => Named::Process,
        VK_OEM_ATTN => Named::Attn,
        VK_OEM_FINISH if is_japanese => Named::Katakana,
        VK_OEM_COPY => Named::Copy,
        VK_OEM_AUTO => Named::Hankaku,
        VK_OEM_ENLW => Named::Zenkaku,
        VK_OEM_BACKTAB => Named::Romaji,
        VK_ATTN => Named::KanaMode,
        VK_CRSEL => Named::CrSel,
        VK_EXSEL => Named::ExSel,
        VK_EREOF => Named::EraseEof,
        VK_PLAY => Named::Play,
        VK_ZOOM => Named::ZoomToggle,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_are_found_in_the_list_made_of_them() {
        for held in 0..EVERY_HELD as Held {
            assert_eq!(super::held(&keys_with(held)), held);
        }
        assert_eq!(without_control(SHIFT | CONTROL), SHIFT);
        assert_eq!(without_control(CONTROL | ALT), CONTROL | ALT);
    }

    #[test]
    fn the_layout_in_use_types_letters_and_numbers() {
        with(|layout| {
            let text = |held, num_lock, vkey, scancode| match layout.gives(
                held,
                num_lock,
                vkey,
                physical_key(scancode),
            ) {
                Gives::Key(key) => key,
                accent => panic!("{accent:?}"),
            };
            // The digit row and the number pad are where they are in every
            // Latin layout; the number pad gives numbers in all of them.
            assert_eq!(
                text(0, true, VK_NUMPAD5, 0x004c),
                Key::Character("5".into())
            );
            assert_eq!(text(0, false, VK_NUMPAD7, 0x0047), Key::Named(Named::Home));
            assert_eq!(
                text(0, false, VK_LEFT, 0xe04b),
                Key::Named(Named::ArrowLeft)
            );
            let space = Key::Named(Named::Space);
            assert_eq!(text(SHIFT, false, VK_SPACE, 0x0039), space);
            let right_alt = text(0, false, VK_MENU, 0xe038);
            let expected = if layout.has_alt_graph {
                Named::AltGraph
            } else {
                Named::Alt
            };
            assert_eq!(right_alt, Key::Named(expected));
        });
    }
}
