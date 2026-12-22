//! Opening links and reading macOS desktop settings. Errors are the
//! system's own text, for the app to put in its own words.

fn link_command(uri: &str) -> Result<std::process::Command, String> {
    let scheme = uri.split_once(':').map(|(scheme, _)| scheme).unwrap_or("");
    if !["http", "https", "mailto"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return Err("Only web and email links can be opened.".into());
    }
    let mut command = std::process::Command::new("/usr/bin/open");
    command.args(["--", uri]);
    Ok(command)
}

/// Opens a web or email link and waits off the UI thread, even if the caller leaves.
pub async fn open_uri(uri: String) -> Result<(), String> {
    let mut command = link_command(&uri)?;
    let (send, result) = iced::futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let _ = send.send(command.status());
        })
        .map_err(|error| error.to_string())?;
    let status = result
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(status.to_string())
    }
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
    #[test]
    fn document_links_only_open_web_and_mail() {
        for uri in [
            "file:///Apps/test",
            "-a",
            "custom:value",
            "/tmp/doc",
            "https",
        ] {
            assert!(super::link_command(uri).is_err());
        }
        for uri in [
            "https://example.org",
            "HTTP://example.org",
            "mailto:a@example.org",
        ] {
            let command = super::link_command(uri).unwrap();
            assert_eq!(command.get_program(), "/usr/bin/open");
            assert!(command.get_args().eq(["--", uri]));
        }
    }
}
