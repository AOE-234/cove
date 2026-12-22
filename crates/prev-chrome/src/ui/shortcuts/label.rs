//! A shortcut written as "Ctrl+Shift+Z", as the platform writes it: macOS puts
//! its symbols in the order Option, Shift, Command before the key, with no plus
//! signs ("⇧⌘Z").

use super::Binding;

impl Binding {
    pub fn label(&self) -> String {
        platform(&self.written())
    }
}

fn platform(label: &str) -> String {
    let (mut modifiers, mut key) = (String::new(), label);
    for (name, symbol) in [("MacControl+", "⌃"), ("Alt+", "⌥"), ("Shift+", "⇧")] {
        if key.contains(name) {
            modifiers.push_str(symbol);
        }
    }
    let command = key.starts_with("Ctrl+");
    for name in ["Ctrl+", "MacControl+", "Alt+", "Shift+"] {
        key = key.strip_prefix(name).unwrap_or(key);
    }
    if command {
        modifiers.push('⌘');
    }
    let key = match key {
        "Left" => "←",
        "Right" => "→",
        "Up" => "↑",
        "Down" => "↓",
        key => key,
    };
    format!("{modifiers}{key}")
}
