//! The main display: its size, and what its colour numbers mean.

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetDC,
    GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, ReleaseDC,
};
use windows::Win32::UI::ColorSystem::GetICMProfileW;
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, PWSTR};

/// The main display's size in pixels.
pub fn main_pixels() -> Option<(u32, u32)> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: the record says its own size.
    unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &raw mut mode) }
        .as_bool()
        .then_some((mode.dmPelsWidth, mode.dmPelsHeight))
        .filter(|(width, height)| *width > 0 && *height > 0)
}

/// How much larger than its smallest the main display shows things.
pub fn main_scale() -> f64 {
    // SAFETY: reads a number.
    f64::from(unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96)) / 96.
}

/// Where windows can go on each display, the main one first: left, top,
/// width and height without the taskbar, in pixels of the desktop.
pub fn work_areas() -> Vec<[i32; 4]> {
    unsafe extern "system" fn found(screen: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut about = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the list is the one given below, which waits for this.
        unsafe {
            let list = &mut *(list.0 as *mut Vec<(bool, [i32; 4])>);
            if GetMonitorInfoW(screen, &mut about).as_bool() {
                let RECT {
                    left,
                    top,
                    right,
                    bottom,
                } = about.rcWork;
                let main = about.dwFlags & MONITORINFOF_PRIMARY != 0;
                list.push((!main, [left, top, right - left, bottom - top]));
            }
        }
        true.into()
    }
    let mut list: Vec<(bool, [i32; 4])> = Vec::new();
    // SAFETY: the list outlives the call, which uses it on this thread only.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(found), LPARAM(&raw mut list as isize)) };
    list.sort_by_key(|(other, _)| *other);
    list.into_iter().map(|(_, area)| area).collect()
}

/// The main display's own colour profile. Nothing when it has none, or
/// when Windows itself turns sRGB into the display's colours (HDR, and
/// Windows 11's automatic colour management).
pub fn main_profile() -> Option<Vec<u8>> {
    if managed_by_windows() {
        return None;
    }
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer has the length given, and the context of the main
    // display is given back.
    let found = unsafe {
        let screen = GetDC(None);
        let found = GetICMProfileW(screen, &raw mut length, Some(PWSTR(path.as_mut_ptr())));
        ReleaseDC(None, screen);
        found
    };
    if !found.as_bool() {
        return None;
    }
    let end = path.iter().position(|&letter| letter == 0)?;
    std::fs::read(String::from_utf16(&path[..end]).ok()?).ok()
}

fn managed_by_windows() -> bool {
    // SAFETY: the lists have the lengths asked for first, and each record
    // says its own size and kind.
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &raw mut paths, &raw mut modes)
            != ERROR_SUCCESS
        {
            return false;
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut paths,
            path.as_mut_ptr(),
            &raw mut modes,
            mode.as_mut_ptr(),
            None,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        path.iter().take(paths as usize).any(|path| {
            let source = path.sourceInfo.Anonymous.modeInfoIdx as usize;
            // The main display is the one at the corner of the desktop.
            let main = mode.get(source).is_some_and(|mode| {
                mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
                    && mode.Anonymous.sourceMode.position.x == 0
                    && mode.Anonymous.sourceMode.position.y == 0
            });
            let mut colour = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            const ENABLED: u32 = 0b0110;
            main && DisplayConfigGetDeviceInfo(&raw mut colour.header) == 0
                && colour.Anonymous.value & ENABLED != 0
        })
    }
}
