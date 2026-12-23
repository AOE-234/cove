//! Handing a file to another program: Windows' Share window, a new email,
//! or a program the reader chose.

use crate::{Wide, io_error};
use std::cell::RefCell;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_NODEREFERENCELINKS,
    FileOpenDialog, IDataTransferManagerInterop, IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetKnownFolderItem,
    SIGDN_FILESYSPATH, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, PCWSTR, s, w};
use windows_collections::IIterable;

thread_local! {
    /// The answer waiting for the Share window to ask for its file.
    static WAITING: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
}

/// Each file shared brings its own answer, and an earlier one goes.
fn stop_waiting() {
    if let Some((manager, token)) = WAITING.take() {
        let _ = manager.RemoveDataRequested(token);
    }
}

/// Opens Windows' own Share window over `window`, from that window's thread,
/// for one file called `title`. `file` runs on a thread of its own once the
/// window asks, and gives the path of what to share or why there is nothing.
/// The program the reader picks may read the file much later. `unseen` hears
/// when no window opens: some Windows have none, and a program run as
/// administrator is told that it opened.
pub fn sheet(
    window: usize,
    title: &OsStr,
    file: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
    unseen: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    /// It asks for the file as it opens, in well under a second on most PCs.
    const LONG: std::time::Duration = std::time::Duration::from_secs(10);
    let asked = std::sync::Arc::new(AtomicBool::new(false));
    let told = asked.clone();
    let title = HSTRING::from(title);
    let file = std::sync::Mutex::new(Some(file));
    stop_waiting();
    if !DataTransferManager::IsSupported().unwrap_or(true) {
        unseen();
        return Ok(());
    }
    let show = || -> windows::core::Result<()> {
        let interop: IDataTransferManagerInterop =
            windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let window = HWND(window as *mut _);
        // SAFETY: a live window of this program.
        let manager: DataTransferManager = unsafe { interop.GetForWindow(window) }?;
        let request = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
            move |_, args| {
                told.store(true, Ordering::Relaxed);
                stop_waiting();
                let request = args.ok()?.Request()?;
                let Some(file) = file.lock().unwrap().take() else {
                    return Ok(());
                };
                let data = request.Data()?;
                data.Properties()?.SetTitle(&title)?;
                let later = request.GetDeferral()?;
                std::thread::spawn(move || {
                    let given = file().and_then(|path| {
                        let name = HSTRING::from(crate::files::plain(&path).as_os_str());
                        StorageFile::GetFileFromPathAsync(&name)
                            .and_then(|file| file.join())
                            .and_then(|file| {
                                let item: IStorageItem = file.cast()?;
                                let items: IIterable<IStorageItem> = vec![Some(item)].into();
                                data.SetStorageItemsReadOnly(&items)
                            })
                            .map_err(|error| error.message())
                    });
                    if let Err(error) = given {
                        let _ = request.FailWithDisplayText(&HSTRING::from(error));
                    }
                    let _ = later.Complete();
                });
                Ok(())
            },
        );
        let token = manager.DataRequested(&request)?;
        WAITING.set(Some((manager, token)));
        // SAFETY: as above.
        unsafe { interop.ShowShareUIForWindow(window) }
    };
    show().map_err(|error| {
        stop_waiting();
        io_error(error)
    })?;
    std::thread::spawn(move || {
        std::thread::sleep(LONG);
        if !asked.load(Ordering::Relaxed) {
            unseen();
        }
    });
    Ok(())
}

/// The part of an old, still current way to start an email with a file:
/// Outlook, Thunderbird and most others answer it.
#[repr(C)]
struct MapiFileDescW {
    reserved: u32,
    flags: u32,
    position: u32,
    path: *const u16,
    name: *const u16,
    kind: *mut core::ffi::c_void,
}

#[repr(C)]
struct MapiMessageW {
    reserved: u32,
    subject: *const u16,
    text: *const u16,
    kind: *const u16,
    received: *const u16,
    conversation: *const u16,
    flags: u32,
    from: *mut core::ffi::c_void,
    recipients: u32,
    to: *mut core::ffi::c_void,
    files: u32,
    file: *const MapiFileDescW,
}

/// Starts an email with the file attached, in the reader's mail program.
/// Returns once that program lets go, so call it on a thread of its own.
/// `false` when there is none that can.
pub fn email(window: usize, path: &Path) -> bool {
    type SendMailW = unsafe extern "system" fn(usize, usize, *const MapiMessageW, u32, u32) -> u32;
    const MAPI_LOGON_UI: u32 = 1;
    const MAPI_DIALOG: u32 = 8;
    const SUCCESS: u32 = 0;
    const USER_ABORT: u32 = 1;
    let name = Wide::new(path.file_name().unwrap_or_default());
    let whole = Wide::new(crate::files::plain(path));
    let file = MapiFileDescW {
        reserved: 0,
        flags: 0,
        position: u32::MAX,
        path: whole.as_ptr().0,
        name: name.as_ptr().0,
        kind: std::ptr::null_mut(),
    };
    let message = MapiMessageW {
        reserved: 0,
        subject: name.as_ptr().0,
        text: std::ptr::null(),
        kind: std::ptr::null(),
        received: std::ptr::null(),
        conversation: std::ptr::null(),
        flags: 0,
        from: std::ptr::null_mut(),
        recipients: 0,
        to: std::ptr::null_mut(),
        files: 1,
        file: &file,
    };
    let _com = crate::com::ready();
    // SAFETY: the call is looked up by name, since a PC may have no mail
    // program; what it reads lives until it returns.
    unsafe {
        let Ok(library) = crate::system_library(w!("mapi32.dll")) else {
            return false;
        };
        let Some(send) = GetProcAddress(library, s!("MAPISendMailW")) else {
            return false;
        };
        let send: SendMailW = std::mem::transmute(send);
        matches!(
            send(0, window, &message, MAPI_LOGON_UI | MAPI_DIALOG, 0),
            SUCCESS | USER_ABORT
        )
    }
}

/// Starts a program or shortcut, with a file to open when given one.
pub fn open_with(program: &Path, file: Option<&Path>) -> io::Result<()> {
    let program = Wide::new(program);
    // Names cannot hold a quote, so quoting the path is enough.
    let words = Wide::new(file.map_or_else(String::new, |file| {
        format!("\"{}\"", crate::files::plain(file).display())
    }));
    let _com = crate::com::ready();
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: program.as_ptr(),
        lpParameters: words.as_ptr(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the words live through the call, which waits for the start.
    unsafe { ShellExecuteExW(&mut about) }.map_err(io_error)
}

/// Asks the reader for programs, starting where the Start menu keeps them.
/// A shortcut is given as itself: one to a web app says more than the
/// browser it leads to. Waits until the reader is done, so not on the
/// thread of a window.
pub fn pick_programs(title: &str, kind: &str, many: bool) -> Vec<PathBuf> {
    let _com = crate::com::ready();
    let (title, kind) = (HSTRING::from(title), HSTRING::from(kind));
    let pick = || -> windows::core::Result<Vec<PathBuf>> {
        // SAFETY: ordinary calls on an object of this thread; the words
        // outlive it.
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            let mut options = dialog.GetOptions()? | FOS_NODEREFERENCELINKS | FOS_FORCEFILESYSTEM;
            if many {
                options |= FOS_ALLOWMULTISELECT;
            }
            dialog.SetOptions(options)?;
            dialog.SetTitle(&title)?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: PCWSTR(kind.as_ptr()),
                pszSpec: w!("*.exe;*.lnk"),
            }])?;
            if let Ok(menu) =
                SHGetKnownFolderItem::<IShellItem>(&FOLDERID_CommonPrograms, KF_FLAG_DEFAULT, None)
            {
                dialog.SetDefaultFolder(&menu)?;
            }
            dialog.Show(crate::window::in_use().map(|window| HWND(window as *mut _)))?;
            let chosen = dialog.GetResults()?;
            (0..chosen.GetCount()?)
                .map(|at| {
                    let name = chosen.GetItemAt(at)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                    let path = PathBuf::from(String::from_utf16_lossy(name.as_wide()));
                    CoTaskMemFree(Some(name.0.cast()));
                    Ok(path)
                })
                .collect()
        }
    };
    pick().unwrap_or_default()
}
