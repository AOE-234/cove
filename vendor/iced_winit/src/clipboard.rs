//! Text on the clipboard, for the fields a reader types in.

use crate::core;
use crate::core::clipboard::Kind;

use prev_windows::clipboard::{Clipboard as Opened, TEXT, text, text_in};

/// Windows' clipboard. It has no second one of [`Kind::Primary`].
#[derive(Debug, Clone, Copy)]
pub struct Clipboard;

impl core::Clipboard for Clipboard {
    fn read(&self, kind: Kind) -> Option<String> {
        if kind == Kind::Primary {
            return None;
        }
        let found = Opened::open().ok()?.read(TEXT)?;

        Some(text_in(&found))
    }

    fn write(&mut self, kind: Kind, contents: String) {
        if kind == Kind::Primary {
            return;
        }
        let copied =
            Opened::open().and_then(|clipboard| clipboard.replace(&[(TEXT, &text(&contents))]));

        if let Err(error) = copied {
            log::error!("the text was not copied: {error}");
        }
    }
}
