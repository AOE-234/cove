//! What Explorer does for apps: the Recycle Bin, showing files and links.

use crate::{Wide, bitmap, com, io_error};
use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{E_ABORT, SIZE};
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    ApplicationDestinations, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOLDERID_Programs, FOLDERID_UserProgramFiles,
    FileOperation, IApplicationDestinations, IFileOperation, IFileOperationProgressSink,
    IFileOperationProgressSink_Impl, ILCreateFromPathW, ILFree, IShellItem, IShellItemImageFactory,
    IShellLinkW, KF_FLAG_CREATE, SHARD_PATHW, SHAddToRecentDocs, SHCreateItemFromParsingName,
    SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
    SHGetKnownFolderPath, SHOpenFolderAndSelectItems, SIGDN, SIGDN_FILESYSPATH,
    SIGDN_NORMALDISPLAY, SIIGBF, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY, SLGP_RAWPATH,
    SetCurrentProcessExplicitAppUserModelID, ShellLink, StrCmpLogicalW,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
use windows::core::{HRESULT, PCWSTR, Ref, implement};

fn called(item: &IShellItem, how: SIGDN) -> Option<String> {
    // SAFETY: the returned string is read once and freed as documented.
    unsafe {
        let name = item.GetDisplayName(how).ok()?;
        let text = name.to_string().ok();
        CoTaskMemFree(Some(name.0.cast()));
        text
    }
}

/// Where an item is on disk.
fn path_of(item: &IShellItem) -> Option<PathBuf> {
    called(item, SIGDN_FILESYSPATH).map(PathBuf::from)
}

/// What Explorer calls a file or program, in the reader's language.
pub fn name(path: &Path) -> Option<String> {
    let _com = com::ready();
    called(&item(path).ok()?, SIGDN_NORMALDISPLAY)
}

/// A picture of a file: its width, height and pixels, a byte each of red,
/// green, blue and how solid.
pub type Picture = (u32, u32, Vec<u8>);

fn picture(path: &Path, side: u32, kind: SIIGBF) -> Option<Picture> {
    use windows::core::Interface;
    let _com = com::ready();
    let factory: IShellItemImageFactory = item(path).ok()?.cast().ok()?;
    let side = side as i32;
    // SAFETY: the bitmap is ours to give back once read.
    unsafe {
        let made = factory.GetImage(SIZE { cx: side, cy: side }, kind).ok()?;
        let pixels = bitmap::to_rgba(made);
        let _ = DeleteObject(made.into());
        pixels
    }
}

/// The icon Explorer shows for a file or program.
pub fn icon(path: &Path, side: u32) -> Option<Picture> {
    picture(path, side, SIIGBF_ICONONLY)
}

/// The small icon Explorer shows for files of a kind, such as `pdf`. No file
/// is asked, so a drive that has gone cannot hold this up.
pub fn kind_icon(kind: &str) -> Option<Picture> {
    let _com = com::ready();
    let name = Wide::new(format!("a.{kind}"));
    let mut found = SHFILEINFOW::default();
    let mut parts = ICONINFO::default();
    // SAFETY: the name and both records outlive the calls. The icon and its
    // two bitmaps are ours to give back once read.
    unsafe {
        SHGetFileInfoW(
            name.as_ptr(),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut found),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_USEFILEATTRIBUTES | SHGFI_ICON | SHGFI_SMALLICON,
        );
        GetIconInfo(found.hIcon, &mut parts).ok()?;
        let pixels = bitmap::to_rgba(parts.hbmColor);
        let _ = DeleteObject(parts.hbmColor.into());
        let _ = DeleteObject(parts.hbmMask.into());
        let _ = DestroyIcon(found.hIcon);
        pixels
    }
}

/// The program the shortcut `link` leads to.
pub fn leads_to(link: &Path) -> Option<PathBuf> {
    use windows::core::Interface;
    let _com = com::ready();
    let link = Wide::new(link);
    let mut name = [0; 1024];
    // SAFETY: ordinary calls on an object of this thread, with a name and
    // room for the answer that outlive them.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).ok()?;
        let file: IPersistFile = shell.cast().ok()?;
        file.Load(link.as_ptr(), STGM_READ).ok()?;
        shell
            .GetPath(&mut name, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()?;
    }
    let end = name.iter().position(|&unit| unit == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&name[..end]).into())
}

/// The preview Explorer shows of what is in a file, if it has one. This
/// may read the whole file, so not on the window's thread.
pub fn thumbnail(path: &Path, side: u32) -> Option<Picture> {
    picture(path, side, SIIGBF_THUMBNAILONLY)
}

/// Opens the file's folder in Explorer with the file selected.
pub fn reveal(path: &Path) -> io::Result<()> {
    let _com = com::ready();
    let name = Wide::new(crate::files::plain(path));
    // SAFETY: the list is made and freed here.
    unsafe {
        let list = ILCreateFromPathW(name.as_ptr());
        if list.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let shown = SHOpenFolderAndSelectItems(list, None, 0);
        ILFree(Some(list));
        shown.map_err(io_error)
    }
}

/// The reader's own folder for programs, and their Start menu.
pub fn program_folders() -> Option<(PathBuf, PathBuf)> {
    let known = |id| {
        // SAFETY: the returned string is read once and freed as documented.
        unsafe {
            let name = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok()?;
            let path = PathBuf::from(String::from_utf16_lossy(name.as_wide()));
            CoTaskMemFree(Some(name.0.cast()));
            Some(path)
        }
    };
    Some((
        known(&FOLDERID_UserProgramFiles)?,
        known(&FOLDERID_Programs)?,
    ))
}

/// Makes the shortcut `link` to a program, grouped with its windows on the
/// taskbar under `id`.
pub fn shortcut(link: &Path, program: &Path, about: &str, id: &str) -> io::Result<()> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::core::Interface;
    let _com = com::ready();
    let (link, program) = (Wide::new(link), Wide::new(crate::files::plain(program)));
    let about = Wide::new(about);
    let make = || -> windows::core::Result<()> {
        // SAFETY: ordinary calls on an object of this thread, with words
        // that outlive them.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
            shell.SetPath(program.as_ptr())?;
            shell.SetDescription(about.as_ptr())?;
            let more: IPropertyStore = shell.cast()?;
            more.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(id))?;
            more.Commit()?;
            shell.cast::<IPersistFile>()?.Save(link.as_ptr(), true)
        }
    };
    make().map_err(io_error)
}

/// Tells Windows a file was opened, for the list under Cove's taskbar icon.
pub fn note_recent(path: &Path) {
    let name = Wide::new(crate::files::plain(path));
    // SAFETY: the name lives through the call.
    unsafe { SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(name.as_ptr().0.cast())) };
}

/// Takes a file, or all of them, off that list again.
pub fn forget_recent(path: Option<&Path>) {
    let _com = crate::com::ready();
    // SAFETY: ordinary calls on objects of this thread. The list belongs to
    // the name given to `set_app_id`, and to no other program.
    let forget = || unsafe {
        let list: IApplicationDestinations =
            CoCreateInstance(&ApplicationDestinations, None, CLSCTX_INPROC_SERVER)?;
        if let Some(id) = APP_ID.get() {
            list.SetAppID(Wide::new(id).as_ptr())?;
        }
        match path {
            Some(path) => list.RemoveDestination(&item(path)?),
            None => list.RemoveAllDestinations(),
        }
    };
    let _: windows::core::Result<()> = forget();
}

static APP_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The name Windows groups Cove's windows and recent files under.
pub fn set_app_id(id: &str) {
    let name = Wide::new(id);
    // SAFETY: the name lives through the call.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(name.as_ptr()) };
    let _ = APP_ID.set(id.to_owned());
}

/// The order Explorer lists names in: 2 before 10, capitals as small.
pub fn order(a: &str, b: &str) -> Ordering {
    let (a, b) = (Wide::new(a), Wide::new(b));
    // SAFETY: both names live through the call.
    unsafe { StrCmpLogicalW(a.as_ptr(), b.as_ptr()) }.cmp(&0)
}

pub(crate) fn item(path: &Path) -> io::Result<IShellItem> {
    let name = Wide::new(crate::files::plain(path));
    // SAFETY: the name is zero-ended and outlives the call.
    unsafe { SHCreateItemFromParsingName(name.as_ptr(), None) }.map_err(io_error)
}

type Outcome = Arc<Mutex<(Option<PathBuf>, Option<HRESULT>)>>;

/// Hears what became of the file: where it landed in the Recycle Bin.
#[implement(IFileOperationProgressSink)]
struct Sink(Outcome);

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    /// Refuses when the drive has no Recycle Bin, as a USB stick or a
    /// server does not: the file would be gone for good.
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows::core::Result<()> {
        const TSF_DELETE_RECYCLE_IF_POSSIBLE: u32 = 0x80;
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE == 0 {
            self.0.lock().unwrap().1 = Some(E_ABORT);
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        landed: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        let mut outcome = self.0.lock().unwrap();
        outcome.0 = landed.as_ref().and_then(path_of);
        outcome.1.get_or_insert(result);
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Moves a file to the Recycle Bin. Gives where it landed. Of a file larger
/// than the bin, Windows asks first whether it may be deleted for good, as
/// File Explorer does. Without that flag it is gone and nobody was told.
pub fn recycle(path: &Path) -> io::Result<Option<PathBuf>> {
    let _com = com::ready();
    let item = item(path)?;
    let outcome = Outcome::default();
    // SAFETY: ordinary COM calls on objects this function owns.
    let done = unsafe {
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(io_error)?;
        operation
            .SetOperationFlags(
                FOF_NOCONFIRMATION
                    | FOF_NOERRORUI
                    | FOF_SILENT
                    | FOF_WANTNUKEWARNING
                    | FOFX_EARLYFAILURE
                    | FOFX_RECYCLEONDELETE,
            )
            .map_err(io_error)?;
        let front = GetActiveWindow();
        if !front.is_invalid() {
            operation.SetOwnerWindow(front).map_err(io_error)?;
        }
        let sink: IFileOperationProgressSink = Sink(outcome.clone()).into();
        operation.DeleteItem(&item, &sink).map_err(io_error)?;
        operation.PerformOperations()
    };
    let (landed, result) = std::mem::take(&mut *outcome.lock().unwrap());
    if result == Some(E_ABORT) {
        return Err(io::Error::other(
            "the Recycle Bin is off, or this drive has none, so the file would be gone for good",
        ));
    }
    done.map_err(io_error)?;
    if let Some(result) = result {
        result.ok().map_err(io_error)?;
    }
    if path.symlink_metadata().is_ok() {
        return Err(io::Error::other("Windows left the file where it was"));
    }
    Ok(landed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_as_in_explorer() {
        assert_eq!(order("Student 2.pdf", "student 10.pdf"), Ordering::Less);
        assert_eq!(order("b", "A"), Ordering::Greater);
        assert_eq!(order("a.pdf", "A.pdf"), Ordering::Equal);
    }

    /// Also with a bin that is switched off, or too small for the file, which
    /// `ci/repo/tools/bin.py` sets up.
    #[test]
    fn a_file_is_in_the_recycle_bin_or_where_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("cove-bin-trial.pdf");
        std::fs::write(&path, vec![b'a'; 3 << 20]).unwrap();
        let moved = recycle(&path);
        println!("{moved:?}");
        match moved {
            Err(_) => assert!(path.exists(), "gone, with an error"),
            Ok(landed) => {
                let landed = landed.expect("gone for good");
                assert_eq!(landed.metadata().unwrap().len(), 3 << 20);
                std::fs::remove_file(&landed).unwrap();
                // Windows keeps the old name in a second file beside it.
                let name = landed.file_name().unwrap().to_str().unwrap();
                let _ = std::fs::remove_file(landed.with_file_name(name.replacen("$R", "$I", 1)));
            }
        }
    }

    #[test]
    fn programs_and_files_have_names_and_icons() {
        let notepad = crate::files::system_root()
            .join("System32")
            .join("notepad.exe");
        let (width, height, pixels) = icon(&notepad, 48).unwrap();
        assert_eq!(pixels.len(), (width * height * 4) as usize);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] == 255)
        );
        assert!(name(&notepad).unwrap().to_lowercase().contains("notepad"));
    }
}
