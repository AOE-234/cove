//! Look Up: Google shows what the word means, in the reader's browser, as
//! Windows has no dictionary of its own. That sends the word out, so the menu
//! names Google, and nothing but that command does it: no key, and no press
//! of the pointer alone.

/// Shows what `word` means. Tests open no browser.
pub fn show(word: &str) {
    let word = word.trim();
    if word.is_empty() || cfg!(any(test, feature = "test-support")) {
        return;
    }
    if let Some(address) = crate::portal::web_search_url(&format!("define {word}")) {
        crate::bg::start(move || {
            let _ = iced::futures::executor::block_on(crate::portal::open_uri(address));
        });
    }
}
