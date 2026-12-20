//! Opening links and printing on macOS, in prev's own words. The
//! desktop's settings (accent color and animations) are read by scramble-ui.

use std::path::PathBuf;

pub use scramble_ui::desktop::{accent_changes, accent_color, animations_enabled};

/// Where a print without the dialog went.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    /// The printer, when the system says which.
    pub printer: Option<String>,
    /// Whether the print dialog showed instead.
    pub dialog: bool,
}

/// The printers a print without the dialog can go to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Printers {
    pub names: Vec<String>,
    pub default: Option<String>,
    /// Whether prints can only go through the print dialog.
    pub dialog_only: bool,
}

/// Builds a Google web-search URL for selected text, collapsing runs of
/// whitespace, capping length safely at 512 characters, and percent-encoding
/// UTF-8 bytes per RFC 3986. Returns `None` when the text is blank.
pub fn web_search_url(query: &str) -> Option<String> {
    let mut normalized = String::new();
    for word in query.split_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(word);
    }
    if normalized.is_empty() {
        return None;
    }
    let capped: String = normalized.chars().take(512).collect();
    let trimmed = capped.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut encoded = String::with_capacity(trimmed.len() * 2);
    for &byte in trimmed.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut encoded, "%{byte:02X}");
        }
    }
    Some(format!("https://www.google.com/search?q={encoded}"))
}

/// Opens `uri` in the default app via `open`.
pub async fn open_uri(uri: String) -> Result<(), String> {
    scramble_ui::desktop::open_uri(uri.clone())
        .await
        .map_err(|error| {
            crate::fl!(
                "app-link-open-failed",
                uri = uri.as_str(),
                error = error.as_str()
            )
        })
}

/// Prints through AppKit's print panel, which must run on the main
/// thread; this waits for it there.
pub async fn print(path: PathBuf, title: String) -> Result<(), String> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    crate::print_macos::on_main(move |mtm| {
        let _ = sender.send(crate::print_macos::print_on_main(mtm, &path, &title));
    });
    receiver
        .await
        .unwrap_or_else(|_| Err(crate::fl!("print-unavailable")))
}

/// Prints the PDF at `path` without the dialog, named `title` in the
/// print queue, to `printer` or the system's default.
pub async fn send(path: PathBuf, title: String, printer: Option<String>) -> Result<Sent, String> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    crate::print_macos::on_main(move |mtm| {
        let _ = sender.send(crate::print_macos::print_to_on_main(
            mtm,
            &path,
            &title,
            printer.as_deref(),
        ));
    });
    let printer = receiver
        .await
        .unwrap_or_else(|_| Err(crate::fl!("print-unavailable")))?;
    Ok(Sent {
        printer: Some(printer),
        dialog: false,
    })
}

/// The system's printers and its default one.
pub async fn printers() -> Result<Printers, String> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    crate::print_macos::on_main(move |mtm| {
        let _ = sender.send(crate::print_macos::printers_on_main(mtm));
    });
    receiver.await.map_err(|_| crate::fl!("print-unavailable"))
}

#[cfg(test)]
mod web_search_tests {
    use super::web_search_url;

    #[test]
    fn document_links_reject_local_files_and_options() {
        for uri in ["file:///tmp/example", "-a", "custom:example"] {
            assert!(iced::futures::executor::block_on(super::open_uri(uri.into())).is_err());
        }
    }

    #[test]
    fn web_search_url_encodes_whitespace_punctuation_and_unicode() {
        assert_eq!(web_search_url("   \n\t  "), None);
        assert_eq!(
            web_search_url("  ATP   synthase\ncomplex  "),
            Some("https://www.google.com/search?q=ATP%20synthase%20complex".into())
        );
        assert_eq!(
            web_search_url("C++ & H2O? 50% + #1"),
            Some(
                "https://www.google.com/search?q=C%2B%2B%20%26%20H2O%3F%2050%25%20%2B%20%231"
                    .into()
            )
        );
        assert_eq!(
            web_search_url("café"),
            Some("https://www.google.com/search?q=caf%C3%A9".into())
        );
        let long = "a".repeat(700);
        let url = web_search_url(&long).unwrap();
        assert_eq!(
            url.strip_prefix("https://www.google.com/search?q=")
                .unwrap()
                .len(),
            512
        );
    }
}
