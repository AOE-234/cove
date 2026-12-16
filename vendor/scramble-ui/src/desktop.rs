//! Opening links and reading macOS desktop settings. Errors are the
//! system's own text, for the app to put in its own words.

use std::sync::OnceLock;

/// Whether the system draws a title bar above the app's windows. macOS
/// does by default; `SCRAMBLE_UI_TITLE_BARS=0` overrides it.
pub fn draws_title_bars() -> bool {
    static DRAWS: OnceLock<bool> = OnceLock::new();
    *DRAWS.get_or_init(|| title_bars_from(|name| std::env::var(name).ok()))
}

fn title_bars_from(var: impl Fn(&str) -> Option<String>) -> bool {
    var("SCRAMBLE_UI_TITLE_BARS").is_none_or(|choice| choice.trim() != "0")
}

/// Opens `uri` in the default app via `open`.
pub async fn open_uri(uri: String) -> Result<(), String> {
    std::process::Command::new("open")
        .arg(&uri)
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Whether macOS animates, the opposite of its Reduce Motion setting.
pub async fn animations_enabled() -> Option<bool> {
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    Some(!workspace.accessibilityDisplayShouldReduceMotion())
}

/// macOS's accent color, as System Settings, Appearance sets it.
pub(crate) fn read_accent() -> Option<(u8, u8, u8)> {
    use objc2_app_kit::{NSColor, NSColorSpace};
    let color =
        NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some((
        channel(color.redComponent()),
        channel(color.greenComponent()),
        channel(color.blueComponent()),
    ))
}

/// The system's accent color.
pub async fn accent_color() -> Option<(u8, u8, u8)> {
    crate::notifications::read_accent_now().await
}

/// The accent color each time macOS changes it.
pub fn accent_changes() -> impl iced::futures::Stream<Item = Option<(u8, u8, u8)>> {
    crate::notifications::accent()
}

#[cfg(test)]
mod tests {
    use super::title_bars_from;

    fn with(vars: &[(&str, &str)]) -> bool {
        title_bars_from(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn the_variable_decides_first() {
        assert!(with(&[]));
        assert!(with(&[("SCRAMBLE_UI_TITLE_BARS", "1")]));
        assert!(!with(&[("SCRAMBLE_UI_TITLE_BARS", "0")]));
    }
}
