//! The warning before Cove moves files to the Recycle Bin, with
//! Cancel as the usual button and a "Don't ask again" box; the note that
//! says which files stayed where they were; and the question before Cove
//! restarts to update.

use prev_windows::dialog;
use raw_window_handle::{RawWindowHandle, WindowHandle};

/// The words of the warning.
pub struct Question {
    pub title: String,
    pub detail: String,
    pub confirm: String,
    pub cancel: String,
    /// The "Don't ask again" box's words, when it has one.
    pub dont_ask: Option<String>,
    /// Return means Cancel. When false, Return confirms.
    pub risky: bool,
}

/// `question` as Windows' own box asks it.
pub fn alert(question: &Question) -> dialog::Question {
    dialog::Question {
        title: question.title.clone(),
        body: question.detail.clone(),
        buttons: vec![question.confirm.clone(), question.cancel.clone()],
        default: usize::from(question.risky),
        cancels: true,
        tick: question.dont_ask.clone(),
        warning: question.risky,
    }
}

/// Shows `question` over `owner`'s window, which takes no clicks until it
/// is answered. `answer` hears, once and on another thread, whether the
/// person agreed and whether they ticked "Don't ask again". Gives false,
/// and calls nothing, when there is no window to show it on.
pub fn ask(
    owner: WindowHandle<'_>,
    question: &Question,
    answer: impl Fn(bool, bool) + Send + 'static,
) -> bool {
    let RawWindowHandle::Win32(handle) = owner.as_raw() else {
        return false;
    };
    let (window, question) = (handle.hwnd.get() as usize, alert(question));
    // Apart from the windows' thread, so they go on drawing meanwhile.
    std::thread::Builder::new()
        .name("question".into())
        .spawn(move || {
            let given = dialog::ask(Some(window), &question);
            let agreed = given.is_some_and(|given| given.button == 0);
            answer(agreed, given.is_some_and(|given| given.ticked));
        })
        .is_ok()
}

/// Says which files stayed where they were, and why. Waits for the answer:
/// Cove may be about to quit, and the note would go with it.
pub fn tell(title: &str, detail: &str, ok: &str) {
    let question = dialog::Question {
        title: title.into(),
        body: detail.into(),
        buttons: vec![ok.into()],
        cancels: true,
        ..Default::default()
    };
    dialog::ask(prev_windows::window::own(), &question);
}
