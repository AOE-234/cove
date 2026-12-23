//! Puts together what Windows tells of a key in several messages.

use std::cell::{Cell, RefCell};
use std::mem;

use iced_core::keyboard::key::{Code, Named, NativeCode, Physical};
use iced_core::keyboard::{Key, Location};
use unicode_segmentation::UnicodeSegmentation;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::TextServices::HKL;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MSG, PM_NOREMOVE, PeekMessageW, WM_CHAR, WM_DEADCHAR, WM_KEYDOWN, WM_KEYFIRST, WM_KEYLAST,
    WM_KEYUP, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::event::KeyEvent;
use crate::layout::{self, CONTROL, Gives, Layout};

/// The keys of one window.
///
/// Pressing a key comes as one `WM_KEYDOWN`, then either one `WM_DEADCHAR`,
/// for an accent that waits for a letter, or a `WM_CHAR` for each UTF-16 unit
/// it types, if any. The event goes out when the next message is about
/// something else. Letting go is a `WM_KEYUP` alone.
#[derive(Default)]
pub(crate) struct Keys {
    /// A press whose text is still coming.
    press: RefCell<Option<Press>>,
    /// The first half of a character that comes in two.
    half: Cell<Option<u16>>,
    /// Looking at the next message can bring one of another program in
    /// between, before this one is done with.
    depth: Cell<u32>,
    /// What came in between, to go out after what it interrupted.
    waiting: RefCell<Vec<KeyEvent>>,
}

/// What a message was about.
enum News {
    /// Not one of these keys, such as Alt-F4.
    Other,
    /// More of it follows.
    Unfinished,
    Event(KeyEvent),
}

impl Keys {
    /// What the application hears of a keyboard message now, or nothing when
    /// it is for Windows to handle.
    pub fn take(
        &self,
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<Vec<KeyEvent>> {
        self.order(|| self.hear(window, message, wparam, lparam))
    }

    /// Gives what `hear` finds, before anything that came while it looked.
    fn order(&self, hear: impl FnOnce() -> News) -> Option<Vec<KeyEvent>> {
        let place = self.waiting.borrow().len();
        self.depth.set(self.depth.get() + 1);
        let news = hear();
        self.depth.set(self.depth.get() - 1);
        match news {
            News::Other => return None,
            News::Unfinished => {}
            News::Event(event) => self.waiting.borrow_mut().insert(place, event),
        }
        Some(if self.depth.get() == 0 {
            self.waiting.take()
        } else {
            Vec::new()
        })
    }

    fn hear(&self, window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> News {
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if message == WM_SYSKEYDOWN && wparam as VIRTUAL_KEY == VK_F4 {
                    return News::Other;
                }
                let next = next_message(window);
                let (press, fake) = layout::with(|layout| {
                    let press = Press::new(layout, wparam, lparam, true);
                    let fake = press.is_from_alt_graph(next.as_ref(), layout);
                    (press, fake)
                });
                self.press.replace(None);
                match next {
                    Some(next) if !is_key(next.message) => {
                        self.press.replace(Some(press));
                        News::Unfinished
                    }
                    _ if fake => News::Unfinished,
                    _ => News::Event(press.finish()),
                }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let release = layout::with(|layout| Press::new(layout, wparam, lparam, false));
                let next = next_message(window);
                if layout::with(|layout| release.is_from_alt_graph(next.as_ref(), layout)) {
                    return News::Unfinished;
                }
                News::Event(release.finish())
            }
            WM_CHAR | WM_SYSCHAR => {
                let mut press = self.press.borrow_mut();
                if press.is_none() && message == WM_SYSCHAR {
                    return News::Other;
                }
                press
                    .get_or_insert_with(Press::of_no_key)
                    .typed
                    .push(wparam as u16);
                drop(press);
                let more = next_message(window)
                    .is_some_and(|next| matches!(next.message, WM_CHAR | WM_SYSCHAR));
                if more {
                    News::Unfinished
                } else {
                    self.finish()
                }
            }
            WM_DEADCHAR | WM_SYSDEADCHAR => self.finish(),
            _ => News::Other,
        }
    }

    fn finish(&self) -> News {
        match self.press.take() {
            Some(mut press) => {
                press.typed = self.whole(press.typed);
                News::Event(press.finish())
            }
            None => News::Other,
        }
    }

    /// Keeps back the first half of a character, for the press that brings
    /// the second: other programs type an emoji with two.
    fn whole(&self, mut typed: Vec<u16>) -> Vec<u16> {
        if let Some(first) = typed.first() {
            let half = self.half.take();
            if let Some(half) = half.filter(|_| matches!(first, 0xdc00..=0xdfff)) {
                typed.insert(0, half);
            }
        }
        if let Some(last) = typed.pop_if(|last| matches!(last, 0xd800..=0xdbff)) {
            self.half.set(Some(last));
        }
        typed
    }
}

struct Press {
    event: KeyEvent,
    /// UTF-16 units.
    typed: Vec<u16>,
    /// Whether the key means what it types: after an accent, that is the
    /// letter with it.
    means_text: bool,
}

impl Press {
    /// Text that comes by itself: after Alt and a number, or from another
    /// program.
    fn of_no_key() -> Self {
        Self {
            event: KeyEvent {
                physical_key: Physical::Unidentified(NativeCode::Unidentified),
                logical_key: Key::Unidentified,
                key_without_modifiers: Key::Unidentified,
                text: None,
                location: Location::Standard,
                pressed: true,
                repeat: false,
            },
            typed: Vec::new(),
            means_text: false,
        }
    }

    fn new(layout: &Layout, wparam: WPARAM, lparam: LPARAM, pressed: bool) -> Self {
        let vkey = wparam as VIRTUAL_KEY;
        let scancode = match scancode_in(lparam) {
            // Some keyboards say only what a media key means.
            // SAFETY: takes numbers.
            0 => unsafe { MapVirtualKeyExW(vkey.into(), MAPVK_VK_TO_VSC_EX, layout.hkl) as u16 },
            scancode => scancode,
        };
        let physical_key = physical_key(scancode);

        let mut keys = [0; 256];
        // SAFETY: as many bytes as Windows writes.
        unsafe { GetKeyboardState(keys.as_mut_ptr()) };
        let held = layout::held(&keys);
        let num_lock = keys[usize::from(VK_NUMLOCK)] & 1 != 0;

        // Windows makes Pause of Ctrl-NumLock, and the other way around.
        let as_named = match physical_key {
            Physical::Code(Code::NumLock) if held & CONTROL != 0 => Some(Named::NumLock),
            Physical::Code(Code::Pause) if held & CONTROL != 0 => Some(Named::Pause),
            _ => None,
        };
        let gives = |held, num_lock| match as_named {
            Some(named) => Gives::Key(Key::Named(named)),
            None => layout.gives(held, num_lock, vkey, physical_key),
        };
        let logical_key = match gives(layout::without_control(held), num_lock) {
            Gives::Key(key) => key,
            Gives::Accent(_) => Key::Unidentified,
        };
        let key_without_modifiers = match gives(0, false) {
            Gives::Key(key) => key,
            // One layout has an accent where another has a plain quote; a
            // shortcut is the same in both.
            Gives::Accent(Some(accent)) => Key::Character(accent.encode_utf8(&mut [0; 4]).into()),
            Gives::Accent(None) => Key::Unidentified,
        };
        let means_text = pressed && held & CONTROL == 0 && matches!(logical_key, Key::Character(_));
        let was_pressed = (lparam >> 30) & 1 != 0;
        Self {
            event: KeyEvent {
                physical_key,
                logical_key,
                key_without_modifiers,
                text: None,
                location: location(scancode, layout.hkl),
                pressed,
                repeat: pressed && was_pressed,
            },
            typed: Vec::new(),
            means_text,
        }
    }

    /// Whether this is the Ctrl that Windows adds before the AltGr key.
    fn is_from_alt_graph(&self, next: Option<&MSG>, layout: &Layout) -> bool {
        const ALT_GRAPH: u16 = 0xe038;
        layout.has_alt_graph
            && self.event.logical_key == Key::Named(Named::Control)
            && next.is_some_and(|next| scancode_in(next.lParam) == ALT_GRAPH)
    }

    fn finish(mut self) -> KeyEvent {
        if !self.typed.is_empty() {
            self.event.text = String::from_utf16(&self.typed).ok().map(Into::into);
        }
        if self.means_text {
            match &self.event.text {
                // An accent and a letter that do not go together come as two
                // characters: the key means what it does by itself.
                Some(text) if text.graphemes(true).nth(1).is_some() => {}
                Some(text) => self.event.logical_key = Key::Character(text.clone()),
                None => self.event.logical_key = Key::Unidentified,
            }
        }
        self.event
    }
}

fn is_key(message: u32) -> bool {
    matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP)
}

/// Which key a message is about, with 0xe000 added for the keys that came to
/// the keyboard later, such as the right Ctrl.
fn scancode_in(lparam: LPARAM) -> u16 {
    let extended = (lparam >> 24) & 1 != 0;
    let scancode = ((lparam >> 16) & 0xff) as u16;
    if extended && scancode != 0 {
        scancode | 0xe000
    } else {
        scancode
    }
}

/// The keyboard message that comes next, which stays where it is. Windows
/// may call a window's procedure within this, so nothing may be borrowed.
fn next_message(window: HWND) -> Option<MSG> {
    // SAFETY: a record of numbers to write, which may all be zero.
    unsafe {
        let mut next: MSG = mem::zeroed();
        (PeekMessageW(&mut next, window, WM_KEYFIRST, WM_KEYLAST, PM_NOREMOVE) != 0).then_some(next)
    }
}

/// Where on the keyboard a key is that there are several of.
fn location(scancode: u16, hkl: HKL) -> Location {
    let extended = scancode & 0xe000 == 0xe000;
    // SAFETY: takes numbers.
    let vkey = unsafe { MapVirtualKeyExW(scancode.into(), MAPVK_VSC_TO_VK_EX, hkl) };
    match vkey as VIRTUAL_KEY {
        VK_LSHIFT | VK_LCONTROL | VK_LMENU | VK_LWIN => Location::Left,
        VK_RSHIFT | VK_RCONTROL | VK_RMENU | VK_RWIN => Location::Right,
        VK_RETURN if extended => Location::Numpad,
        VK_INSERT | VK_DELETE | VK_END | VK_DOWN | VK_NEXT | VK_LEFT | VK_CLEAR | VK_RIGHT
        | VK_HOME | VK_UP | VK_PRIOR
            if !extended =>
        {
            Location::Numpad
        }
        VK_NUMPAD0..=VK_NUMPAD9 | VK_DECIMAL | VK_DIVIDE | VK_MULTIPLY | VK_SUBTRACT | VK_ADD => {
            Location::Numpad
        }
        vkey if vkey == VK_ABNT_C2 as VIRTUAL_KEY => Location::Numpad,
        _ => Location::Standard,
    }
}

/// The key of a scancode, as <https://www.w3.org/TR/uievents-code/> names it.
pub(crate) fn physical_key(scancode: u16) -> Physical {
    Physical::Code(match scancode {
        0x0029 => Code::Backquote,
        0x002b => Code::Backslash,
        0x000e => Code::Backspace,
        0x001a => Code::BracketLeft,
        0x001b => Code::BracketRight,
        0x0033 => Code::Comma,
        0x000b => Code::Digit0,
        0x0002 => Code::Digit1,
        0x0003 => Code::Digit2,
        0x0004 => Code::Digit3,
        0x0005 => Code::Digit4,
        0x0006 => Code::Digit5,
        0x0007 => Code::Digit6,
        0x0008 => Code::Digit7,
        0x0009 => Code::Digit8,
        0x000a => Code::Digit9,
        0x000d => Code::Equal,
        0x0056 => Code::IntlBackslash,
        0x0073 => Code::IntlRo,
        0x007d => Code::IntlYen,
        0x001e => Code::KeyA,
        0x0030 => Code::KeyB,
        0x002e => Code::KeyC,
        0x0020 => Code::KeyD,
        0x0012 => Code::KeyE,
        0x0021 => Code::KeyF,
        0x0022 => Code::KeyG,
        0x0023 => Code::KeyH,
        0x0017 => Code::KeyI,
        0x0024 => Code::KeyJ,
        0x0025 => Code::KeyK,
        0x0026 => Code::KeyL,
        0x0032 => Code::KeyM,
        0x0031 => Code::KeyN,
        0x0018 => Code::KeyO,
        0x0019 => Code::KeyP,
        0x0010 => Code::KeyQ,
        0x0013 => Code::KeyR,
        0x001f => Code::KeyS,
        0x0014 => Code::KeyT,
        0x0016 => Code::KeyU,
        0x002f => Code::KeyV,
        0x0011 => Code::KeyW,
        0x002d => Code::KeyX,
        0x0015 => Code::KeyY,
        0x002c => Code::KeyZ,
        0x000c => Code::Minus,
        0x0034 => Code::Period,
        0x0028 => Code::Quote,
        0x0027 => Code::Semicolon,
        0x0035 => Code::Slash,
        0x0038 => Code::AltLeft,
        0xe038 => Code::AltRight,
        0x003a => Code::CapsLock,
        0xe05d => Code::ContextMenu,
        0x001d => Code::ControlLeft,
        0xe01d => Code::ControlRight,
        0x001c => Code::Enter,
        0xe05b => Code::SuperLeft,
        0xe05c => Code::SuperRight,
        0x002a => Code::ShiftLeft,
        0x0036 => Code::ShiftRight,
        0x0039 => Code::Space,
        0x000f => Code::Tab,
        0x0079 => Code::Convert,
        0x0072 => Code::Lang1, // for non-Korean layout
        0xe0f2 => Code::Lang1, // for Korean layout
        0x0071 => Code::Lang2, // for non-Korean layout
        0xe0f1 => Code::Lang2, // for Korean layout
        0x0070 => Code::KanaMode,
        0x007b => Code::NonConvert,
        0xe053 => Code::Delete,
        0xe04f => Code::End,
        0xe047 => Code::Home,
        0xe052 => Code::Insert,
        0xe051 => Code::PageDown,
        0xe049 => Code::PageUp,
        0xe050 => Code::ArrowDown,
        0xe04b => Code::ArrowLeft,
        0xe04d => Code::ArrowRight,
        0xe048 => Code::ArrowUp,
        0xe045 => Code::NumLock,
        0x0052 => Code::Numpad0,
        0x004f => Code::Numpad1,
        0x0050 => Code::Numpad2,
        0x0051 => Code::Numpad3,
        0x004b => Code::Numpad4,
        0x004c => Code::Numpad5,
        0x004d => Code::Numpad6,
        0x0047 => Code::Numpad7,
        0x0048 => Code::Numpad8,
        0x0049 => Code::Numpad9,
        0x004e => Code::NumpadAdd,
        0x007e => Code::NumpadComma,
        0x0053 => Code::NumpadDecimal,
        0xe035 => Code::NumpadDivide,
        0xe01c => Code::NumpadEnter,
        0x0059 => Code::NumpadEqual,
        0x0037 => Code::NumpadMultiply,
        0x004a => Code::NumpadSubtract,
        0x0001 => Code::Escape,
        0x003b => Code::F1,
        0x003c => Code::F2,
        0x003d => Code::F3,
        0x003e => Code::F4,
        0x003f => Code::F5,
        0x0040 => Code::F6,
        0x0041 => Code::F7,
        0x0042 => Code::F8,
        0x0043 => Code::F9,
        0x0044 => Code::F10,
        0x0057 => Code::F11,
        0x0058 => Code::F12,
        0x0064 => Code::F13,
        0x0065 => Code::F14,
        0x0066 => Code::F15,
        0x0067 => Code::F16,
        0x0068 => Code::F17,
        0x0069 => Code::F18,
        0x006a => Code::F19,
        0x006b => Code::F20,
        0x006c => Code::F21,
        0x006d => Code::F22,
        0x006e => Code::F23,
        0x0076 => Code::F24,
        0xe037 => Code::PrintScreen,
        0x0054 => Code::PrintScreen, // Alt + PrintScreen
        0x0046 => Code::ScrollLock,
        0x0045 => Code::Pause,
        0xe046 => Code::Pause, // Ctrl + Pause
        0xe06a => Code::BrowserBack,
        0xe066 => Code::BrowserFavorites,
        0xe069 => Code::BrowserForward,
        0xe032 => Code::BrowserHome,
        0xe067 => Code::BrowserRefresh,
        0xe065 => Code::BrowserSearch,
        0xe068 => Code::BrowserStop,
        0xe06b => Code::LaunchApp1,
        0xe021 => Code::LaunchApp2,
        0xe06c => Code::LaunchMail,
        0xe022 => Code::MediaPlayPause,
        0xe06d => Code::MediaSelect,
        0xe024 => Code::MediaStop,
        0xe019 => Code::MediaTrackNext,
        0xe010 => Code::MediaTrackPrevious,
        0xe05e => Code::Power,
        0xe02e => Code::AudioVolumeDown,
        0xe020 => Code::AudioVolumeMute,
        0xe030 => Code::AudioVolumeUp,
        _ => return Physical::Unidentified(NativeCode::Windows(scancode)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: &str, typed: &str) -> KeyEvent {
        Press {
            event: KeyEvent {
                physical_key: physical_key(0x001e),
                logical_key: Key::Character(key.into()),
                key_without_modifiers: Key::Character(key.into()),
                text: None,
                location: Location::Standard,
                pressed: true,
                repeat: false,
            },
            typed: typed.encode_utf16().collect(),
            means_text: true,
        }
        .finish()
    }

    #[test]
    fn a_key_means_what_it_types() {
        for (typed, means) in [("a", "a"), ("\u{e4}", "\u{e4}"), ("\u{1f600}", "\u{1f600}")] {
            let event = press("a", typed);
            assert_eq!(event.logical_key, Key::Character(means.into()));
            assert_eq!(event.text.as_deref(), Some(typed));
        }
        // An accent that does not go with the letter.
        let event = press("x", "\u{b4}x");
        assert_eq!(event.logical_key, Key::Character("x".into()));
        assert_eq!(event.text.as_deref(), Some("\u{b4}x"));
        assert_eq!(press("a", "").logical_key, Key::Unidentified);
    }

    #[test]
    fn an_emoji_in_two_halves_is_put_together() {
        let keys = Keys::default();
        assert_eq!(keys.whole(vec![0xd83d]), []);
        assert_eq!(keys.whole(vec![]), []);
        assert_eq!(keys.whole(vec![0xde00]), [0xd83d, 0xde00]);
        assert_eq!(keys.whole(vec![0xd83d, 0xde00]), [0xd83d, 0xde00]);
        // A half whose other half never came.
        assert_eq!(keys.whole(vec![0xd83d]), []);
        assert_eq!(keys.whole(vec![0x61]), [0x61]);
        assert_eq!(keys.whole(vec![0xde00]), [0xde00]);
    }

    #[test]
    fn a_key_that_comes_in_between_goes_out_after() {
        let keys = Keys::default();
        let key = |name: &str| News::Event(press(name, name));
        let names = |events: Option<Vec<KeyEvent>>| -> Vec<String> {
            let events = events.unwrap();
            events
                .iter()
                .map(|event| event.text.as_ref().unwrap().to_string())
                .collect()
        };
        let first = keys.order(|| {
            let second = keys.order(|| {
                assert!(keys.order(|| key("c")).unwrap().is_empty());
                key("b")
            });
            assert!(second.unwrap().is_empty());
            assert!(keys.order(|| key("d")).unwrap().is_empty());
            assert!(keys.order(|| News::Other).is_none());
            key("a")
        });
        assert_eq!(names(first), ["a", "b", "c", "d"]);
        assert_eq!(names(keys.order(|| key("e"))), ["e"]);
    }

    #[test]
    fn keys_that_look_alike_are_told_apart() {
        assert_eq!(scancode_in(0x001d << 16), 0x001d);
        assert_eq!(scancode_in(0x011d << 16), 0xe01d);
        assert_eq!(physical_key(0x001d), Physical::Code(Code::ControlLeft));
        assert_eq!(physical_key(0xe01d), Physical::Code(Code::ControlRight));
        assert_eq!(physical_key(0x0053), Physical::Code(Code::NumpadDecimal));
        assert_eq!(physical_key(0xe053), Physical::Code(Code::Delete));
        assert_eq!(
            physical_key(0xe0ff),
            Physical::Unidentified(NativeCode::Windows(0xe0ff))
        );
    }
}
