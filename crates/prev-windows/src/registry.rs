//! What Windows remembers for this reader: texts and numbers by name under
//! folders called keys, all below `HKEY_CURRENT_USER`.

use crate::{Wide, io_error};
use std::io;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::core::PCWSTR;

/// Sets a text; with no name, the key's own.
pub fn set(key: &str, name: Option<&str>, value: &str) -> io::Result<()> {
    let key = Wide::new(key);
    let name = name.map(Wide::new);
    let value = Wide::new(value);
    let units = value.units().len() + 1;
    // SAFETY: the three texts live through the call, which copies them.
    let done = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ref().map_or(PCWSTR::null(), Wide::as_ptr),
            REG_SZ.0,
            Some(value.as_ptr().0.cast()),
            (units * 2) as u32,
        )
    };
    done.ok().map_err(io_error)
}

pub fn set_number(key: &str, name: &str, value: u32) -> io::Result<()> {
    let (key, name) = (Wide::new(key), Wide::new(name));
    // SAFETY: the texts and the number live through the call.
    let done = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_DWORD.0,
            Some((&raw const value).cast()),
            size_of::<u32>() as u32,
        )
    };
    done.ok().map_err(io_error)
}

/// A text set before; with an empty name, the key's own.
pub fn text(key: &str, name: &str) -> Option<String> {
    let (key, name) = (Wide::new(key), Wide::new(name));
    let mut text = vec![0u16; 2048];
    let mut length = (text.len() * 2) as u32;
    // SAFETY: the room has the length given.
    let done = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut length),
        )
    };
    (done == ERROR_SUCCESS)
        .then(|| String::from_utf16_lossy(&text[..(length as usize / 2).saturating_sub(1)]))
}

/// Removes one value; none there is fine.
pub fn remove(key: &str, name: &str) {
    let (key, name) = (Wide::new(key), Wide::new(name));
    // SAFETY: both names live through the call.
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
}

/// Removes a key and all below it; none there is fine.
pub fn remove_tree(key: &str) -> io::Result<()> {
    let key = Wide::new(key);
    // SAFETY: the name lives through the call.
    let done = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
    if done == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        done.ok().map_err(io_error)
    }
}
