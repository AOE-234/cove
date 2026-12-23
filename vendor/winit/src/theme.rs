//! Light and dark, as Windows is set to and as it draws a window's frame.

use std::ptr;

use windows_sys::Win32::Foundation::{BOOL, HWND};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::w;

use crate::window::Theme;

/// What Settings > Personalization > Colors says for apps. Light, as Windows
/// itself has it, where nothing is said.
pub(crate) fn system() -> Theme {
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: a number of the size given to write; left alone by a failure.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        );
    }
    if light == 0 {
        Theme::Dark
    } else {
        Theme::Light
    }
}

/// Draws what Windows draws of the window light or dark.
pub(crate) fn set_frame(window: HWND, theme: Theme) {
    let dark = BOOL::from(theme == Theme::Dark);
    // The number the attribute had until Windows 10 2004.
    const EARLIER: i32 = 19;
    for attribute in [DWMWA_USE_IMMERSIVE_DARK_MODE, EARLIER] {
        // SAFETY: one number of the size given to read.
        let done = unsafe {
            DwmSetWindowAttribute(
                window,
                attribute as u32,
                (&raw const dark).cast(),
                size_of::<BOOL>() as u32,
            )
        };
        if done >= 0 {
            return;
        }
    }
}
