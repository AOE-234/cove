//! Processes and the state of the computer.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0,
};
use windows::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetLocaleInfoEx, LOCALE_SLONGDATE,
};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Memory::{
    CreateMemoryResourceNotification, LowMemoryResourceNotification,
};
use windows::Win32::System::SystemInformation::{
    GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::core::PWSTR;

/// Whether process `id` still runs. When that cannot be told, it is taken
/// to be running.
pub fn is_running(id: u32) -> bool {
    // SAFETY: the handle is checked, used here only, and closed once.
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) {
            Ok(process) => process,
            Err(error) => return error.code() != ERROR_INVALID_PARAMETER.to_hresult(),
        };
        let mut code = 0;
        let asked = GetExitCodeProcess(process, &raw mut code);
        let _ = CloseHandle(process);
        asked.is_err() || code == STILL_ACTIVE.0 as u32
    }
}

/// Another program that runs, or ran until just now. While this is held its
/// number cannot come to mean a different one.
pub struct Process(OwnedHandle);

impl Process {
    pub fn open(id: u32) -> Option<Self> {
        let wanted = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        // SAFETY: the handle is checked and has one owner.
        unsafe {
            let process = OpenProcess(wanted, false, id).ok()?;
            Some(Self(OwnedHandle::from_raw_handle(process.0)))
        }
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// Whether it has ended, or does within `wait`.
    pub fn ended(&self, wait: Duration) -> bool {
        let wait = u32::try_from(wait.as_millis()).unwrap_or(INFINITE);
        // SAFETY: a live handle.
        unsafe { WaitForSingleObject(self.handle(), wait) == WAIT_OBJECT_0 }
    }

    /// The file it was started from.
    pub fn program(&self) -> Option<PathBuf> {
        let mut letters = vec![0u16; 32 * 1024];
        let mut length = letters.len() as u32;
        // SAFETY: the buffer has the length given.
        unsafe {
            QueryFullProcessImageNameW(
                self.handle(),
                PROCESS_NAME_WIN32,
                PWSTR(letters.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        Some(OsString::from_wide(&letters[..length as usize]).into())
    }
}

/// Whether any program but this one runs from the file `program`.
pub fn running(program: &Path) -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let name = program.file_name().unwrap_or_default();
    let mut found = Vec::new();
    // SAFETY: each record says its own size, and the list is closed.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return true;
        };
        let mut one = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(list, &mut one);
        while more.is_ok() {
            let end = one
                .szExeFile
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(0);
            if OsString::from_wide(&one.szExeFile[..end]).eq_ignore_ascii_case(name)
                && one.th32ProcessID != std::process::id()
            {
                found.push(one.th32ProcessID);
            }
            more = Process32NextW(list, &mut one);
        }
        let _ = CloseHandle(list);
    }
    found.into_iter().filter_map(Process::open).any(|process| {
        !process.ended(Duration::ZERO)
            && process
                .program()
                .is_some_and(|other| crate::files::same(&other, program))
    })
}

/// The SHA-256 of `bytes`.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut sum = [0; 32];
    // SAFETY: the input is read and the sum written during the call.
    let done = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut sum) };
    assert!(done.is_ok(), "Windows can always add up a file");
    sum
}

/// A name nothing else has: 32 digits in five groups.
pub fn unique() -> String {
    let id = windows::core::GUID::new().unwrap_or_default().to_u128();
    let digits = format!("{id:032x}");
    [0..8, 8..12, 12..16, 16..20, 20..32]
        .map(|part| &digits[part])
        .join("-")
}

/// Which Windows this is, as its build number: 22000 is the first Windows 11.
pub fn windows_build() -> u32 {
    let mut about = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: the record says its own size.
    let _ = unsafe { RtlGetVersion(&mut about) };
    about.dwBuildNumber
}

/// Whether the reader pays for what they download, or has a limit.
pub fn metered() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let cost = || -> windows::core::Result<bool> {
        let cost = NetworkInformation::GetInternetConnectionProfile()?.GetConnectionCost()?;
        let kind = cost.NetworkCostType()?;
        Ok(kind == NetworkCostType::Fixed || kind == NetworkCostType::Variable)
    };
    let _com = crate::com::ready();
    cost().unwrap_or(false)
}

/// How many files and other things this program holds open, and how many
/// threads it runs. For tests that nothing is left behind.
pub fn handles_and_threads() -> (u32, u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let (mut handles, mut threads) = (0, 0);
    // SAFETY: each record says its own size, and the list is closed.
    unsafe {
        let _ = GetProcessHandleCount(GetCurrentProcess(), &mut handles);
        if let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) {
            let mut one = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            let mut more = Thread32First(list, &mut one);
            while more.is_ok() {
                threads += u32::from(one.th32OwnerProcessID == std::process::id());
                more = Thread32Next(list, &mut one);
            }
            let _ = CloseHandle(list);
        }
    }
    (handles, threads)
}

/// How much memory the computer has, in bytes.
pub fn memory() -> Option<u64> {
    let mut about = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the record says its own size.
    unsafe { GlobalMemoryStatusEx(&mut about) }.ok()?;
    (about.ullTotalPhys > 0).then_some(about.ullTotalPhys)
}

/// Calls `low` on a thread of its own when the computer runs short of
/// memory, and again each half minute that it stays so.
pub fn watch_memory(low: fn()) {
    let watch = move || {
        // SAFETY: the handle is this thread's for as long as Cove runs.
        unsafe {
            let Ok(short) = CreateMemoryResourceNotification(LowMemoryResourceNotification) else {
                return;
            };
            while WaitForSingleObject(short, INFINITE).0 == 0 {
                low();
                std::thread::sleep(Duration::from_secs(30));
            }
        }
    };
    let _ = std::thread::Builder::new()
        .name("memory".into())
        .stack_size(64 * 1024)
        .spawn(watch);
}

/// Removes a program a moment after it has ended, which it cannot do itself
/// while it runs, and then its folder if nothing else is in there.
pub fn remove_later(program: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let system = crate::files::system_root().join("System32");
    std::process::Command::new(system.join("cmd.exe"))
        // The command looks for `ping` in this folder first.
        .current_dir(system)
        // Tries once a second for a quarter of a minute. Waiting by asking
        // this computer for an answer needs no console.
        .raw_arg(
            "/d /v:off /c \"(for /l %i in (1,1,15) do @if exist \"%COVE_PROGRAM%\" \
             (ping -n 2 127.0.0.1 >nul & del /q \"%COVE_PROGRAM%\")) \
             & rmdir \"%COVE_FOLDER%\"\"",
        )
        // As settings of its own, so that no letter in a name is read as
        // part of the command.
        .env("COVE_PROGRAM", program)
        .env("COVE_FOLDER", program.parent().unwrap_or(program))
        .creation_flags(NO_WINDOW)
        .spawn()
        .map(drop)
}

/// Lets a program without a console window write to the terminal it was
/// started from. Windows ends it when that terminal closes.
pub fn attach_console() {
    // SAFETY: takes no pointers, and does nothing without such a terminal.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Today's date the way the reader's settings write it, with the month's
/// name: the long date without the day of the week.
pub fn today() -> String {
    let mut letters = [0u16; 128];
    // SAFETY: each call is given the room it may fill, and says how much
    // it used, its zero counted.
    let length = unsafe {
        let used = GetLocaleInfoEx(None, LOCALE_SLONGDATE, Some(&mut letters)) as usize;
        let long = String::from_utf16_lossy(&letters[..used.saturating_sub(1)]);
        let form = crate::Wide::new(without_weekday(&long));
        let used = GetDateFormatEx(
            None,
            Default::default(),
            None,
            form.as_ptr(),
            Some(&mut letters),
            None,
        );
        if used > 0 {
            used
        } else {
            GetDateFormatEx(None, DATE_SHORTDATE, None, None, Some(&mut letters), None)
        }
    };
    String::from_utf16_lossy(&letters[..(length as usize).saturating_sub(1)])
}

/// `form` without `dddd`, the day of the week, and the comma or words that
/// went with it; the month in short, as `Dec 22, 2026`.
fn without_weekday(form: &str) -> String {
    let short = form.replace("MMMM", "MMM");
    let mut parts: Vec<&str> = short.split("dddd").collect();
    if parts.len() == 2 {
        let edge = |c: char| c.is_whitespace() || matches!(c, ',' | '،' | '.' | '-');
        parts = vec![
            parts[0].trim_end_matches(edge),
            parts[1].trim_start_matches(edge),
        ];
        parts.retain(|part| !part.is_empty());
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_has_no_day_of_the_week() {
        assert_eq!(without_weekday("dddd, MMMM d, yyyy"), "MMM d, yyyy");
        assert_eq!(without_weekday("d MMMM yyyy"), "d MMM yyyy");
        assert_eq!(without_weekday("dddd d MMMM yyyy"), "d MMM yyyy");
        assert!(today().contains("20"), "{}", today());
    }

    #[test]
    fn the_computer_has_memory() {
        assert!(memory().unwrap() > 1 << 30);
    }
}
