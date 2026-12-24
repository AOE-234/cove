//! Which file is which, and moves that never lose or overwrite one.

use crate::{Wide, io_error};
use std::collections::BTreeMap;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::{ERROR_SHARING_VIOLATION, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_READ, FILE_ID_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileIdInfo, FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard,
    GetDriveTypeW, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetVolumeInformationByHandleW, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING,
    MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACE_FILE_FLAGS, ReOpenFile, ReplaceFileW,
    WIN32_FIND_STREAM_DATA,
};
use windows::Win32::System::SystemServices::FILE_SUPPORTS_OPEN_BY_FILE_ID;
use windows::core::PCWSTR;

/// One revision of one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub len: u64,
    /// Zero on a drive that gives files no number of their own. `id` then
    /// tells one revision from the next, never one file from another.
    pub volume: u64,
    pub id: u64,
    pub modified_sec: i64,
    pub modified_nsec: i64,
    pub links: u32,
}

/// 1601 to 1970 in the 100 nanosecond steps Windows counts.
const EPOCH: i64 = 116_444_736_000_000_000;

fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

fn by_handle(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the open file outlives the call, which fills the local record.
    unsafe { GetFileInformationByHandle(handle(file), &raw mut info) }.map_err(io_error)?;
    Ok(info)
}

/// Whether the drive gives a file one number for life. NTFS, ReFS and most
/// servers do. A FAT stick numbers a file by its place in the folder list,
/// so the number changes with the name.
fn numbers_files(file: &File) -> bool {
    let mut flags = 0u32;
    // SAFETY: the open file outlives the call, which fills the local number.
    let asked = unsafe {
        GetVolumeInformationByHandleW(handle(file), None, None, None, Some(&raw mut flags), None)
    };
    asked.is_ok() && flags & FILE_SUPPORTS_OPEN_BY_FILE_ID != 0
}

/// Whether the drive a folder is on numbers its files, a link followed. This
/// says nothing about any file there, so it does not count as a look at one.
pub fn folder_numbers_files(folder: &Path) -> bool {
    OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(folder)
        .is_ok_and(|folder| numbers_files(&folder))
}

/// The same file, wherever its name points by now, opened again to read.
fn again(file: &File) -> io::Result<File> {
    let shared = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: opens the same file again, for reading, as a handle of its own.
    unsafe {
        let again = ReOpenFile(
            handle(file),
            FILE_GENERIC_READ.0,
            shared,
            Default::default(),
        );
        Ok(File::from_raw_handle(again.map_err(io_error)?.0))
    }
}

/// What a file starts and ends with. Files copied to a stick in one go share
/// their date and often their length, so at a look only this tells a file put
/// in another's place there.
fn ends(file: &File, len: u64) -> io::Result<Vec<u8>> {
    const PART: u64 = 4096;
    let again = again(file)?;
    let mut parts = vec![0; PART.min(len) as usize];
    again.seek_read(&mut parts, 0)?;
    let mut last = vec![0; PART.min(len) as usize];
    again.seek_read(&mut last, len.saturating_sub(PART))?;
    parts.extend(last);
    Ok(parts)
}

/// The facts of an open file, wherever its name points by now.
pub fn facts(file: &File) -> io::Result<Facts> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let info = by_handle(file)?;
    let join = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    let len = join(info.nFileSizeHigh, info.nFileSizeLow);
    let (mut volume, mut id) = (0, 0);
    if numbers_files(file) {
        volume = u64::from(info.dwVolumeSerialNumber);
        id = join(info.nFileIndexHigh, info.nFileIndexLow);
        let mut wide = FILE_ID_INFO::default();
        // SAFETY: the buffer is the record this question fills, of its size.
        let asked = unsafe {
            GetFileInformationByHandleEx(
                handle(file),
                FileIdInfo,
                (&raw mut wide).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            )
        };
        if asked.is_ok() {
            volume = wide.VolumeSerialNumber;
            let whole = u128::from_le_bytes(wide.FileId.Identifier);
            id = whole as u64 ^ (whole >> 64) as u64;
        }
    } else if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
        // Not the date it was made: Windows gives a file the one of another
        // that had its name just before.
        let mut hash = DefaultHasher::new();
        info.dwVolumeSerialNumber.hash(&mut hash);
        ends(file, len)?.hash(&mut hash);
        id = hash.finish();
    }
    let modified = join(
        info.ftLastWriteTime.dwHighDateTime,
        info.ftLastWriteTime.dwLowDateTime,
    ) as i64
        - EPOCH;
    Ok(Facts {
        len,
        volume,
        id,
        modified_sec: modified.div_euclid(10_000_000),
        modified_nsec: modified.rem_euclid(10_000_000) * 100,
        links: info.nNumberOfLinks,
    })
}

/// The files Cove has read or written on drives that do not number them, by
/// their facts, and a mark of all each held. Two there can share their facts
/// and differ between their ends. Once both were read under the same facts
/// neither is known any more.
static HELD: Mutex<BTreeMap<HeldAs, Option<u64>>> = Mutex::new(BTreeMap::new());

type HeldAs = (u64, u64, i64, i64);

fn held_as(facts: &Facts) -> HeldAs {
    (facts.id, facts.len, facts.modified_sec, facts.modified_nsec)
}

fn contents(file: &File) -> io::Result<u64> {
    use std::hash::{DefaultHasher, Hasher};
    use std::io::Read;
    let (mut file, mut hash) = (again(file)?, DefaultHasher::new());
    let mut part = vec![0; 1 << 18];
    loop {
        match file.read(&mut part)? {
            0 => return Ok(hash.finish()),
            read => hash.write(&part[..read]),
        }
    }
}

/// A file that cannot be read whole, as its stick was pulled out or it was
/// deleted meanwhile, says nothing about another with the same facts.
fn remember(
    file: &File,
    facts: &Facts,
    mark: impl Fn(Option<&Option<u64>>, u64) -> Option<u64>,
) -> io::Result<()> {
    if facts.volume == 0 {
        let now = contents(file)?;
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        let mark = mark(held.get(&held_as(facts)), now);
        held.insert(held_as(facts), mark);
    }
    Ok(())
}

/// The facts of an open file Cove is about to read, by which [`known`] will
/// tell it from any other.
pub fn reading(file: &File) -> io::Result<Facts> {
    let facts = facts(file)?;
    remember(file, &facts, |before, now| {
        before
            .is_none_or(|before| *before == Some(now))
            .then_some(now)
    })?;
    Ok(facts)
}

/// The facts of an open file Cove has just written, in the same way. It is
/// dated here, as Windows can date a file again when its writer closes it,
/// unless the writer has set the date itself.
pub fn wrote(file: &File) -> io::Result<Facts> {
    let mut date = SystemTime::now();
    if !numbers_files(file) {
        // exFAT passes over a date the file has already, and then dates it
        // again when it is closed. After another one this one counts.
        file.set_modified(date - Duration::from_secs(60))?;
    }
    loop {
        file.set_modified(date)?;
        let facts = facts(file)?;
        // Some sticks count in steps of two seconds. Two revisions of one
        // file in one step would pass for each other.
        if facts.volume != 0 || held(&facts).is_none() {
            remember(file, &facts, |_, now| Some(now))?;
            return Ok(facts);
        }
        date += Duration::from_secs(2);
    }
}

/// The mark of all a file with these facts held when Cove read or wrote it.
/// Kept with the facts once Cove closes, it tells the file later on.
pub fn mark(facts: &Facts) -> Option<u64> {
    held(facts).flatten()
}

/// Takes back a [`mark`] kept from an earlier run. With another read since,
/// a file on a stick is not known.
pub fn kept(facts: &Facts, mark: u64) {
    if facts.volume == 0 {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        held.entry(held_as(facts))
            .and_modify(|now| *now = now.filter(|now| *now == mark))
            .or_insert(Some(mark));
    }
}

fn held(facts: &Facts) -> Option<Option<u64>> {
    let held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    held.get(&held_as(facts)).copied()
}

/// Whether files with these facts were read that hold different things.
pub fn doubtful(facts: &Facts) -> bool {
    facts.volume == 0 && held(facts) == Some(None)
}

/// As [`at`], for whoever is about to replace, move or hand on a file Cove
/// has read. One that holds anything else gets facts no file has. On a stick
/// this reads the file whole.
pub fn known(path: &Path) -> io::Result<(Facts, Metadata)> {
    let file = open_name(path)?;
    let mut facts = facts(&file)?;
    if facts.volume == 0
        && let Some(before) = held(&facts)
        && before != Some(contents(&file)?)
    {
        facts = Facts {
            id: 0,
            len: u64::MAX,
            ..facts
        };
    }
    Ok((facts, file.metadata()?))
}

/// Opens the name itself, a link included, only to ask about it. This works
/// on a file another program has open and refuses to share.
fn open_name(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
}

/// The facts of what is at `path` now, and its ordinary metadata, both from
/// one opening. A link is described itself, not followed.
pub fn at(path: &Path) -> io::Result<(Facts, Metadata)> {
    let file = open_name(path)?;
    Ok((facts(&file)?, file.metadata()?))
}

/// Whether both names lead to one file, links followed. Where the drive
/// numbers its files a second name for one counts too; elsewhere only the
/// place itself does.
pub fn same(a: &Path, b: &Path) -> bool {
    let open = |path| {
        OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path)
            .and_then(|file| facts(&file))
    };
    if let (Ok(a), Ok(b)) = (std::fs::canonicalize(a), std::fs::canonicalize(b))
        && a == b
    {
        return true;
    }
    matches!((open(a), open(b)), (Ok(a), Ok(b)) if a.volume != 0 && (a.volume, a.id) == (b.volume, b.id))
}

/// Opens a file to read it, without following a link at its name. Until it is
/// closed no other program can write, move or delete it.
pub fn open_steady(path: &Path) -> io::Result<File> {
    no_follow(OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0)).open(path)
}

/// Opens a folder, not what a link there leads to, to ask about it.
pub fn open_folder(path: &Path) -> io::Result<File> {
    let folder = open_name(path)?;
    if folder.metadata()?.is_dir() {
        Ok(folder)
    } else {
        Err(io::ErrorKind::NotADirectory.into())
    }
}

/// Opens an ordinary file without following a link at its name.
pub fn no_follow(options: &mut OpenOptions) -> &mut OpenOptions {
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
}

/// Whether Explorer hides the file.
pub fn hidden(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0
}

/// Whether the file is marked Read-only, which no program may write over.
pub fn read_only(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_READONLY.0 != 0
}

/// Whether reading the file would first download it, as OneDrive's
/// online-only files do.
pub fn cloud_only(metadata: &Metadata) -> bool {
    let waits = FILE_ATTRIBUTE_OFFLINE.0
        | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
    metadata.file_attributes() & waits != 0
}

/// Windows refuses to move a file while a virus scanner, a thumbnailer or
/// another program holds it. The first two let go within moments.
fn when_let_go(mut attempt: impl FnMut() -> windows::core::Result<()>) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match attempt().map_err(io_error) {
            Err(error) if refused(&error) && tries < 12 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10 * tries));
            }
            result => return result,
        }
    }
}

/// Whether another program holding the file refused this, or may have.
pub fn refused(error: &io::Error) -> bool {
    shut(error) || error.kind() == io::ErrorKind::PermissionDenied
}

/// Whether another program has the file open and lets nobody else in.
pub fn shut(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32)
}

/// Whether another program has the file at `path` open in a way that lets
/// nobody put a new one in its place. Waits a moment for one that is about
/// to let go. Asks for just what replacing the file asks for, and changes
/// nothing.
pub fn kept_open(path: &Path) -> bool {
    let mut options = OpenOptions::new();
    options.access_mode(FILE_GENERIC_READ.0 | DELETE.0);
    for tries in 1..=5 {
        match options.open(path) {
            Err(error) if shut(&error) => {
                std::thread::sleep(Duration::from_millis(10 * tries));
            }
            _ => return false,
        }
    }
    true
}

fn move_with(from: &Path, to: &Path, flags: MOVE_FILE_FLAGS) -> io::Result<()> {
    let (from, to) = (Wide::path(from), Wide::path(to));
    // SAFETY: both names are zero-ended and outlive the call.
    when_let_go(|| unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) })
}

/// Renames, refusing when anything already has the new name.
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    move_with(from, to, MOVEFILE_WRITE_THROUGH)
}

/// Renames over whatever has the new name.
pub fn move_over(from: &Path, to: &Path) -> io::Result<()> {
    move_with(from, to, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)
}

/// Gives `path` the file at `staged`, and sets the file `path` had aside at
/// `aside`, a free name beside them. Where the drive numbers its files one
/// step does it all, and nothing is left that could fail. The new file then
/// takes over the old one's permissions, tags, download mark and creation
/// date. A stick takes two moves, and no file has the name between them, so
/// nothing is done there but the moves.
pub fn exchange(staged: &Path, path: &Path, aside: &Path) -> io::Result<()> {
    let done = if numbers_files(&open_name(staged)?) {
        replace(staged, path, aside)
    } else {
        move_new(path, aside).and_then(|()| {
            move_new(staged, path).inspect_err(|_| {
                let _ = move_new(aside, path);
            })
        })
    };
    if done.is_err() && exists(aside) {
        return Err(io::Error::other(format!(
            "Cove couldn’t restore the file. The previous file is at {}.",
            aside.display()
        )));
    }
    done
}

fn replace(staged: &Path, path: &Path, aside: &Path) -> io::Result<()> {
    let (new, old, backup) = (Wide::path(staged), Wide::path(path), Wide::path(aside));
    when_let_go(|| {
        // SAFETY: the names are zero-ended and outlive the call.
        let replaced = unsafe {
            ReplaceFileW(
                old.as_ptr(),
                new.as_ptr(),
                backup.as_ptr(),
                REPLACE_FILE_FLAGS(0),
                None,
                None,
            )
        };
        // It can stop with the old file already set aside. That goes back
        // before anything is tried again or reported.
        if replaced.is_err() && !exists(path) && exists(aside) {
            // SAFETY: as above.
            unsafe { MoveFileExW(backup.as_ptr(), old.as_ptr(), MOVEFILE_WRITE_THROUGH) }?;
        }
        replaced
    })
}

/// Gives `to` what `from` keeps beside its text: the mark of a file that
/// came from the internet, and other programs' tags. [`exchange`] would
/// carry them over too, but dates the new file again as it does.
pub fn copy_streams(from: &Path, to: &Path) -> io::Result<()> {
    let name = Wide::path(from);
    let mut stream = WIN32_FIND_STREAM_DATA::default();
    // SAFETY: the name outlives the call, which fills the local record.
    let search = unsafe {
        FindFirstStreamW(
            name.as_ptr(),
            FindStreamInfoStandard,
            (&raw mut stream).cast(),
            None,
        )
    };
    // A drive without streams has none to carry over.
    let Ok(search) = search else {
        return Ok(());
    };
    let beside = |path: &Path, stream: &str| {
        let mut path = path.as_os_str().to_owned();
        path.push(stream);
        PathBuf::from(path)
    };
    let copied = loop {
        let end = stream
            .cStreamName
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(0);
        let found = String::from_utf16_lossy(&stream.cStreamName[..end]);
        // ":name:$DATA"; the text itself has no name.
        if let Some(name) = found.strip_suffix(":$DATA").filter(|name| name.len() > 1) {
            let copy = File::open(beside(from, name))
                .and_then(|mut old| io::copy(&mut old, &mut File::create(beside(to, name))?));
            if let Err(error) = copy {
                break Err(error);
            }
        }
        // SAFETY: the search is open, and the call fills the local record.
        if unsafe { FindNextStreamW(search, (&raw mut stream).cast()) }.is_err() {
            break Ok(());
        }
    };
    // SAFETY: closes the search opened above, once.
    let _ = unsafe { FindClose(search) };
    copied
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// `path` without the `\\?\` that some parts of Windows refuse. A path that
/// would mean another file without it stays whole: `Quiz.pdf.` would lose
/// its last dot, and a drive without a letter has no other name.
pub fn plain(path: &Path) -> PathBuf {
    let Some(long) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) else {
        return path.to_path_buf();
    };
    let short = long
        .strip_prefix(r"UNC\")
        .map_or_else(|| long.to_owned(), |server| format!(r"\\{server}"));
    // Only works on the words; it does not look at the drive.
    match std::path::absolute(&short) {
        Ok(meant) if meant.as_os_str() == short.as_str() => meant,
        _ => path.to_path_buf(),
    }
}

/// Whether `path` is on a disk of this PC, rather than on a stick or a
/// server. Windows knows that of a drive's letter without asking the drive.
pub fn own_disk(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    const FIXED: u32 = 3;
    let Some(Component::Prefix(drive)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = drive.kind() else {
        return false;
    };
    let root = [letter, b':', b'\\', 0].map(u16::from);
    // SAFETY: the name is zero-ended and outlives the call.
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == FIXED }
}

/// The folder Windows itself is in.
pub fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_no_disk_of_this_pc() {
        assert!(own_disk(&system_root()));
        assert!(!own_disk(Path::new(r"\\server\share\Quiz.pdf")));
        assert!(!own_disk(Path::new("Quiz.pdf")));
    }

    #[test]
    fn exchanging_swaps_the_files_and_keeps_each_ones_number() {
        let folder = tempfile::tempdir().unwrap();
        let [path, staged, aside] =
            ["graded.pdf", "staged", "aside"].map(|n| folder.path().join(n));
        std::fs::write(&path, b"old").unwrap();
        std::fs::write(&staged, b"new one").unwrap();
        let (old, new) = (at(&path).unwrap().0, at(&staged).unwrap().0);
        exchange(&staged, &path, &aside).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new one");
        assert_eq!(std::fs::read(&aside).unwrap(), b"old");
        assert_eq!(at(&path).unwrap().0, new);
        assert_eq!(at(&aside).unwrap().0, old);
        assert!(!staged.exists());
    }

    /// Longer than the 260 letters most calls of Windows stop at.
    #[test]
    fn a_file_deep_in_long_folders_can_be_replaced_and_renamed() {
        let home = tempfile::tempdir().unwrap();
        let folder = home
            .path()
            .join("a folder".repeat(12))
            .join("b".repeat(150));
        std::fs::create_dir_all(&folder).unwrap();
        let [path, staged, aside] = ["graded.pdf", "staged", "aside"].map(|n| folder.join(n));
        assert!(path.as_os_str().len() > 260);
        std::fs::write(&path, b"old").unwrap();
        std::fs::write(&staged, b"new").unwrap();
        copy_streams(&path, &staged).unwrap();
        exchange(&staged, &path, &aside).unwrap();
        move_new(&aside, &staged).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(std::fs::read(&staged).unwrap(), b"old");
        move_over(&staged, &path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
    }

    #[test]
    fn paths_read_as_people_write_them() {
        for (long, short) in [
            (r"\\?\UNC\server\share\a.pdf", r"\\server\share\a.pdf"),
            (r"\\?\C:\Users\me\a.pdf", r"C:\Users\me\a.pdf"),
            (r"C:\a.pdf", r"C:\a.pdf"),
            // Without it each of these would be another file, or none.
            (r"\\?\C:\me\Quiz.pdf.", r"\\?\C:\me\Quiz.pdf."),
            (r"\\?\C:\me\Quiz.pdf ", r"\\?\C:\me\Quiz.pdf "),
            (r"\\?\Volume{0-1}\a.pdf", r"\\?\Volume{0-1}\a.pdf"),
        ] {
            assert_eq!(plain(Path::new(long)), Path::new(short));
        }
    }

    #[test]
    fn a_new_name_is_never_taken_from_another_file() {
        let folder = tempfile::tempdir().unwrap();
        let [from, to] = ["from", "to"].map(|n| folder.path().join(n));
        std::fs::write(&from, b"a").unwrap();
        std::fs::write(&to, b"b").unwrap();
        let error = move_new(&from, &to).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).unwrap(), b"b");
        assert_eq!(std::fs::read(&from).unwrap(), b"a");
    }

    #[test]
    fn a_file_put_in_anothers_place_has_other_facts() {
        let folder = tempfile::tempdir().unwrap();
        let [path, other] = ["work.pdf", "other"].map(|n| folder.path().join(n));
        std::fs::write(&path, b"same size").unwrap();
        std::fs::write(&other, b"SAME SIZE").unwrap();
        let time = std::fs::metadata(&path).unwrap().modified().unwrap();
        File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(time)
            .unwrap();
        let before = at(&path).unwrap().0;
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(&other, &path).unwrap();
        let after = at(&path).unwrap().0;
        assert_eq!(
            (before.len, before.modified_nsec),
            (after.len, after.modified_nsec)
        );
        assert_ne!(before, after, "Windows can hand the old creation date on");
    }

    /// The same blank quiz copied to a stick for each student.
    #[test]
    fn a_file_deleted_while_it_is_read_leaves_its_copies_known() {
        let folder = tempfile::tempdir().unwrap();
        let [first, second] = ["First.pdf", "Second.pdf"].map(|n| folder.path().join(n));
        let now = SystemTime::now();
        for path in [&first, &second] {
            std::fs::write(path, b"the same blank quiz").unwrap();
            let file = File::options().write(true).open(path).unwrap();
            file.set_modified(now).unwrap();
        }
        let file = File::open(&first).unwrap();
        let facts = facts(&file).unwrap();
        std::fs::remove_file(&first).unwrap();
        let _ = remember(&file, &facts, |_, now| Some(now));
        assert!(!doubtful(&facts));
        let opened = reading(&File::open(&second).unwrap()).unwrap();
        assert_eq!(known(&second).unwrap().0, opened);
    }

    /// A stick counts time in steps of two seconds, and a save can fall on one.
    #[test]
    fn a_file_put_away_after_the_next_step_in_time_is_still_known() {
        use std::io::Write as _;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Quiz.pdf");
        let mut file = File::create_new(&path).unwrap();
        file.write_all(b"graded").unwrap();
        file.sync_all().unwrap();
        let written = wrote(&file).unwrap();
        std::thread::sleep(Duration::from_millis(2100));
        drop(file);
        assert_eq!(known(&path).unwrap().0, written);
    }

    /// Two quizzes copied to a stick in one go, apart only in the grade.
    #[test]
    fn a_file_that_differs_only_in_the_middle_is_not_taken_for_the_one_read() {
        let folder = tempfile::tempdir().unwrap();
        let [path, other] = ["Quiz.pdf", "other"].map(|n| folder.path().join(n));
        let quiz = |grade: &str| {
            let half = "a".repeat(10_000);
            format!("{half}{grade}{half}").into_bytes()
        };
        let now = SystemTime::now();
        for (path, grade) in [(&path, "B+"), (&other, "D-")] {
            std::fs::write(path, quiz(grade)).unwrap();
            let file = File::options().write(true).open(path).unwrap();
            file.set_modified(now).unwrap();
        }
        let opened = reading(&File::open(&path).unwrap()).unwrap();
        assert_eq!(known(&path).unwrap().0, opened);
        assert_ne!(
            contents(&File::open(&path).unwrap()).unwrap(),
            contents(&File::open(&other).unwrap()).unwrap()
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(&other, &path).unwrap();
        assert_ne!(known(&path).unwrap().0, opened);
        assert_eq!(std::fs::read(&path).unwrap(), quiz("D-"));
        // Read as well, they are too alike to write over either. Cove's own
        // write settles what the file holds.
        reading(&File::open(&path).unwrap()).unwrap();
        assert_ne!(known(&path).unwrap().0, opened);
        assert_eq!(doubtful(&opened), opened.volume == 0);
        let written = wrote(&File::options().write(true).open(&path).unwrap()).unwrap();
        assert_eq!(known(&path).unwrap().0, written);
        // Cove starts again, and knows it by what it kept.
        if let Some(before) = mark(&written) {
            let restart = || _ = HELD.lock().unwrap().remove(&held_as(&written));
            restart();
            kept(&written, before);
            assert_eq!(known(&path).unwrap().0, written);
            // Another came to its place meanwhile.
            restart();
            kept(&written, !before);
            assert_ne!(known(&path).unwrap().0, written);
        }
    }
}
