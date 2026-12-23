//! Opens links, and reads Windows' own settings.
#![allow(unsafe_code, reason = "Calls Windows' settings and link opener")]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IPAPERSIZE, LOCALE_RETURN_NUMBER};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::{GUID, HSTRING, PCWSTR, w};

/// Letter's number among Windows' paper sizes (`DMPAPER_LETTER`).
const DMPAPER_LETTER: u32 = 1;

fn checked(uri: &str) -> Result<HSTRING, String> {
    let scheme = uri.split_once(':').map(|(scheme, _)| scheme).unwrap_or("");
    if !["http", "https", "mailto"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return Err("Only web and email links can be opened.".into());
    }
    Ok(HSTRING::from(uri))
}

/// Opens a web or email link and waits off the UI thread, even if the caller leaves.
pub async fn open_uri(uri: String) -> Result<(), String> {
    let uri = checked(&uri)?;
    let (send, result) = iced::futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .spawn(move || {
            // SAFETY: both strings end in zero and outlive the call. The
            // checked scheme makes this a link, never a program to run.
            let shown = unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    &uri,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            // Numbers up to 32 are errors, as the function documents.
            let _ = send.send(shown.0 as usize > 32);
        })
        .map_err(|error| error.to_string())?;
    if result.await.map_err(|error| error.to_string())? {
        Ok(())
    } else {
        Err("Windows found no app for this link.".into())
    }
}

/// The reader's Documents folder, wherever OneDrive or they have moved it.
pub fn documents() -> Option<PathBuf> {
    known(&FOLDERID_Documents)
}

/// Where the reader's browsers save.
pub fn downloads() -> Option<PathBuf> {
    known(&FOLDERID_Downloads)
}

fn known(folder: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows gives a path that ends in zero, freed here once it is
    // copied.
    unsafe {
        let path = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
        let copied = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Some(copied.into())
    }
}

/// Whether the usual paper here is Letter rather than A4, from the paper size
/// Windows keeps for the reader's region.
pub fn letter_paper() -> bool {
    let mut paper = 0u32;
    // SAFETY: a number is asked for, written over the two letters it takes.
    let written = unsafe {
        let room = std::slice::from_raw_parts_mut((&raw mut paper).cast::<u16>(), 2);
        GetLocaleInfoEx(None, LOCALE_IPAPERSIZE | LOCALE_RETURN_NUMBER, Some(room))
    };
    written > 0 && paper == DMPAPER_LETTER
}

/// Whether Windows animates: Settings, Accessibility, Animation effects.
pub async fn animations_enabled() -> Option<bool> {
    let mut on = windows::core::BOOL(1);
    // SAFETY: the setting is a BOOL, written to one on the stack.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    Some(on.as_bool())
}

/// Windows' accent color, as Settings, Personalization sets it.
pub(crate) fn read_accent() -> Option<(u8, u8, u8)> {
    let mut color = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: a number is asked for, and that is what is given room.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut color).cast()),
            Some(&raw mut size),
        )
    };
    let [red, green, blue, _] = color.to_le_bytes();
    (read == ERROR_SUCCESS).then_some((red, green, blue))
}

/// The system's accent color.
pub async fn accent_color() -> Option<(u8, u8, u8)> {
    read_accent()
}

/// The accent color each time Windows changes it.
pub fn accent_changes() -> impl iced::futures::Stream<Item = Option<(u8, u8, u8)>> {
    crate::notifications::accent()
}

#[cfg(test)]
mod tests {
    #[test]
    fn document_links_only_open_web_and_mail() {
        for uri in [
            "file:///C:/Windows/System32/calc.exe",
            "C:\\Windows\\System32\\calc.exe",
            "-a",
            "custom:value",
            "https",
        ] {
            assert!(super::checked(uri).is_err(), "{uri}");
        }
        for uri in [
            "https://example.org",
            "HTTP://example.org",
            "mailto:a@example.org",
        ] {
            assert_eq!(super::checked(uri).unwrap(), uri);
        }
    }
}
