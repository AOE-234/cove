//! Windows tells windows, not programs, when a preference changes. The app
//! passes that on by calling [`changed`]; everyone listening here then
//! hears the new value once.

use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use std::sync::Mutex;

type Accent = Option<(u8, u8, u8)>;
type List<T> = Mutex<Vec<(UnboundedSender<T>, Option<T>)>>;

static KEYBOARD: List<Option<bool>> = Mutex::new(Vec::new());
static ACCENT: List<Accent> = Mutex::new(Vec::new());

fn publish<T: Copy + Eq>(list: &List<T>, value: T) {
    let mut list = list.lock().unwrap_or_else(|e| e.into_inner());
    list.retain_mut(|(sender, last)| {
        if sender.is_closed() {
            return false;
        }
        if *last == Some(value) {
            return true;
        }
        *last = Some(value);
        sender.unbounded_send(value).is_ok()
    });
}

fn listen<T: Copy + Eq>(list: &List<T>, now: T) -> UnboundedReceiver<T> {
    let (tx, rx) = mpsc::unbounded();
    list.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((tx, None));
    publish(list, now);
    rx
}

/// Call this on the interface's thread when a window hears that the
/// keyboard's language or the system's colors changed.
pub fn changed() {
    publish(&KEYBOARD, crate::input::keyboard_right_to_left());
    publish(&ACCENT, crate::desktop::read_accent());
}

pub fn keyboard() -> UnboundedReceiver<Option<bool>> {
    listen(&KEYBOARD, crate::input::keyboard_right_to_left())
}

pub fn accent() -> UnboundedReceiver<Accent> {
    listen(&ACCENT, crate::desktop::read_accent())
}
