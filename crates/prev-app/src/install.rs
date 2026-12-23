//! Cove installs itself: the one file people download copies itself into
//! the reader's own programs folder, with no administrator needed, and adds
//! itself to the Start menu, to Settings' list of apps and to Open with.
//! Their settings, recent files and versions stay when it goes.

use std::io;
use std::path::{Path, PathBuf};

use prev_windows::dialog::{Question, ask};
use prev_windows::files::move_new;
use prev_windows::{registry, shell};

use crate::default_app::{self, ID, NAME};

const LISTED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AOE234.Cove";
const PROGRAM: &str = "Cove.exe";
/// What the copy an update or a second install takes the place of is called,
/// before a number of its own. Windows lets a running program be renamed but
/// not replaced.
const BEFORE: &str = "Cove before ";
/// The same for the one being put in place.
const FRESH: &str = "Cove new ";
/// The licenses of all that Cove is built from, which go wherever it goes.
const LICENSES: &str = "Licenses.txt";

/// A name nothing has had, and by its form nothing but Cove gives.
fn own_name(start: &str) -> String {
    format!("{start}{}.exe", prev_windows::system::unique())
}

fn is_own(name: &str) -> bool {
    let number = [BEFORE, FRESH]
        .iter()
        .find_map(|start| name.strip_prefix(start)?.strip_suffix(".exe"));
    number.is_some_and(|number| {
        let parts: Vec<_> = number.split('-').map(str::len).collect();
        parts == [8, 4, 4, 4, 12] && number.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit())
    })
}

/// Where things go.
struct Places {
    folder: PathBuf,
    link: PathBuf,
}

impl Places {
    fn usual() -> io::Result<Self> {
        let (programs, menu) = shell::program_folders()
            .ok_or_else(|| io::Error::other("Windows gave no folder for programs"))?;
        Ok(Self {
            folder: programs.join(NAME),
            link: menu.join("Cove.lnk"),
        })
    }
}

/// Where Cove's program is on a PC it was installed on.
pub fn program() -> io::Result<PathBuf> {
    Places::usual().map(|places| places.folder.join(PROGRAM))
}

/// This program's own file, when it is the installed Cove.
pub fn installed() -> Option<PathBuf> {
    let (own, usual) = (std::env::current_exe().ok()?, program().ok()?);
    prev_windows::files::same(&own, &usual).then_some(usual)
}

/// Puts `new` in the place of the program at `program`, keeping the one
/// before it until that has closed. Says where that one is.
#[expect(
    clippy::disallowed_methods,
    reason = "Replaces Cove's own program, never a document"
)]
pub fn swap(new: &Path, program: &Path) -> io::Result<Option<PathBuf>> {
    let folder = program.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(folder)?;
    let fresh = folder.join(own_name(FRESH));
    let done = write_out(new, &fresh).and_then(|()| put_in_place(&fresh, program, folder));
    if done.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    done
}

/// Copies the program alone: Windows would warn of the installed Cove again
/// for the mark a download carries. It is on the disk before it has its
/// name, so a PC that loses power finds one Cove or the other whole.
fn write_out(new: &Path, fresh: &Path) -> io::Result<()> {
    let mut file = std::fs::File::create_new(fresh)?;
    io::copy(&mut std::fs::File::open(new)?, &mut file)?;
    file.sync_all()
}

#[expect(
    clippy::disallowed_methods,
    reason = "Replaces Cove's own program, never a document"
)]
fn put_in_place(fresh: &Path, program: &Path, folder: &Path) -> io::Result<Option<PathBuf>> {
    if !program.exists() {
        return move_new(fresh, program).map(|()| None);
    }
    // The old one gets a second name and the new one takes the first in one
    // step, so whatever stops this, there is a Cove under that name.
    let kept = folder.join(own_name(BEFORE));
    if std::fs::hard_link(program, &kept).is_ok() {
        if std::fs::rename(fresh, program).is_ok() {
            return Ok(Some(kept));
        }
        let _ = std::fs::remove_file(kept);
    }
    // One that runs can only be moved out of the way.
    let aside = folder.join(own_name(BEFORE));
    move_new(program, &aside)?;
    if let Err(error) = move_new(fresh, program) {
        move_new(&aside, program)?;
        return Err(error);
    }
    Ok(Some(aside))
}

#[expect(
    clippy::disallowed_methods,
    reason = "Writes Cove's own list of licenses"
)]
fn write_licenses(folder: &Path) -> io::Result<()> {
    let packed: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/licenses.gz"));
    let mut file = std::fs::File::create(folder.join(LICENSES))?;
    io::copy(&mut flate2::read::GzDecoder::new(packed), &mut file).map(drop)
}

/// Removes programs an update left behind, once they have closed.
#[expect(
    clippy::disallowed_methods,
    reason = "Removes Cove's own earlier program"
)]
fn clear(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(is_own) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Tidies up after an update, once an installed Cove has run for a while. An
/// update put in place as Cove closed has nothing watching it start, so the
/// program before it stays until this one has shown that it runs.
pub fn tidy() {
    const PROVEN: std::time::Duration = std::time::Duration::from_secs(60);
    drop(prev::bg::spawn(|| {
        std::thread::sleep(PROVEN);
        if let Ok(places) = Places::usual()
            && std::env::current_exe().is_ok_and(|exe| exe.starts_with(&places.folder))
        {
            #[cfg(feature = "public-updates")]
            if crate::updater::at_work() {
                return;
            }
            clear(&places.folder);
        }
    }));
}

/// Whether the program is Cove, by what `build.rs` writes in each. Other
/// programs may well be called Cove too, and install themselves here.
fn is_cove(program: &Path) -> io::Result<bool> {
    let mark: Vec<u8> = "Built on prev by Scramble Tools"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let held = std::fs::read(program)?;
    Ok(held.windows(mark.len()).any(|part| part == mark))
}

/// Refuses to take the place of another program that is called Cove.
fn only_over_cove(program: &Path) -> io::Result<()> {
    if program.exists() && !is_cove(program)? {
        return Err(io::Error::other(format!(
            "Another program is already installed as {}. Remove it first, or use Cove without \
             installing it.",
            program.display()
        )));
    }
    Ok(())
}

/// The names Cove's shortcut in the Start menu can have.
fn shortcuts(places: &Places) -> impl Iterator<Item = PathBuf> {
    std::iter::once("Cove.lnk".to_owned())
        .chain((2..10).map(|n| format!("Cove {n}.lnk")))
        .map(|name| places.link.with_file_name(name))
}

/// Whether a shortcut leads to this Cove, and not to another program.
fn ours(link: &Path, program: &Path) -> bool {
    shell::leads_to(link).is_some_and(|to| to == program || prev_windows::files::same(&to, program))
}

/// Where Cove's shortcut in the Start menu is or goes, if a name is left.
/// Another program's there, or one the reader made, keeps its name.
fn shortcut(places: &Places, program: &Path) -> Option<PathBuf> {
    shortcuts(places).find(|link| !link.exists() || ours(link, program))
}

/// Removes every shortcut to Cove. One can have a number from a time when
/// another program had the plain name.
#[expect(clippy::disallowed_methods, reason = "Removes Cove's own shortcuts")]
fn remove_shortcuts(places: &Places, program: &Path) {
    for link in shortcuts(places).filter(|link| ours(link, program)) {
        let _ = std::fs::remove_file(link);
    }
}

fn install() -> io::Result<PathBuf> {
    let places = Places::usual()?;
    let own = std::env::current_exe()?;
    let program = places.folder.join(PROGRAM);
    if own != program {
        only_over_cove(&program)?;
        swap(&own, &program)?;
    }
    write_licenses(&places.folder)?;
    if let Some(link) = shortcut(&places, &program) {
        let about = "Read and mark up PDFs, photos and Markdown";
        shell::shortcut(&link, &program, about, ID)?;
    }
    let shown = program.to_string_lossy();
    let size = program.metadata()?.len() / 1024;
    for (name, value) in [
        ("DisplayName", NAME),
        ("DisplayVersion", crate::VERSION),
        ("DisplayIcon", &shown),
        ("Publisher", "AOE-234"),
        ("InstallLocation", &places.folder.to_string_lossy()),
        ("UninstallString", &format!("\"{shown}\" --uninstall")),
    ] {
        registry::set(LISTED, Some(name), value)?;
    }
    for (name, value) in [
        ("NoModify", 1),
        ("NoRepair", 1),
        ("EstimatedSize", size as u32),
    ] {
        registry::set_number(LISTED, name, value)?;
    }
    default_app::register_program(&program)?;
    Ok(program)
}

#[expect(
    clippy::disallowed_methods,
    reason = "Removes Cove's own list of licenses"
)]
fn uninstall() -> io::Result<()> {
    let places = Places::usual()?;
    let program = places.folder.join(PROGRAM);
    only_over_cove(&program)?;
    // Windows removes no program that runs, and it may hold unsaved work.
    if prev_windows::system::running(&program) {
        return Err(io::Error::other(
            "Cove is open. Close it, then remove it again.",
        ));
    }
    default_app::forget_program(&program)?;
    registry::remove_tree(LISTED)?;
    remove_shortcuts(&places, &program);
    prev::share::copies::clear();
    clear(&places.folder);
    let _ = std::fs::remove_file(places.folder.join(LICENSES));
    // This program cannot remove itself while it runs, so Windows' own
    // command line does a moment after it has ended. The folder goes with it
    // unless someone has put something else there.
    prev_windows::system::remove_later(&program)
}

fn say(title: &str, body: String) {
    let question = Question {
        title: title.into(),
        body,
        buttons: vec!["OK".into()],
        cancels: true,
        ..Question::default()
    };
    ask(None, &question);
}

/// `Cove.exe --install` and `--uninstall`, for Settings and for scripts.
pub fn run(wanted: bool) {
    if wanted {
        if let Err(error) = install() {
            eprintln!("Cove could not be installed: {error}");
            std::process::exit(1);
        }
        return;
    }
    let sure = Question {
        title: "Remove Cove from this PC?".into(),
        body: "Your documents stay as they are. So do Cove’s settings, recent files and \
               versions, in case you come back."
            .into(),
        buttons: vec!["Remove".into(), "Cancel".into()],
        cancels: true,
        ..Question::default()
    };
    let quiet = std::env::args().any(|word| word == "--quiet");
    if !quiet && ask(None, &sure).is_none_or(|answer| answer.button != 0) {
        return;
    }
    if let Err(error) = uninstall() {
        if quiet {
            eprintln!("Cove could not be removed: {error}");
        } else {
            say("Cove could not be removed", error.to_string());
        }
        std::process::exit(1);
    }
}

/// Whether this program is the file people download, by its name.
fn is_setup(program: &Path) -> bool {
    program
        .file_stem()
        .is_some_and(|name| name.to_string_lossy().to_lowercase().contains("setup"))
}

/// Offers to install the file people download. True when the installed
/// Cove has started in its place.
pub fn offered() -> bool {
    if !std::env::current_exe().is_ok_and(|exe| is_setup(&exe)) {
        return false;
    }
    let offer = Question {
        title: "Install Cove?".into(),
        body: "Cove goes in your own programs folder and the Start menu. It needs no \
               administrator, and you can remove it in Settings at any time."
            .into(),
        buttons: vec!["Install".into(), "Just open it".into()],
        cancels: true,
        ..Question::default()
    };
    if ask(None, &offer).is_none_or(|answer| answer.button != 0) {
        return false;
    }
    let started = install().and_then(|program| prev_windows::share::open_with(&program, None));
    match started {
        Ok(()) => true,
        Err(error) => {
            say("Cove could not be installed", error.to_string());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_program_takes_the_place_of_the_one_before() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("Programs").join(PROGRAM);
        let new = folder.path().join("download.exe");
        let mark = |file: &Path| format!("{}:Zone.Identifier", file.display());
        for text in ["one", "two", "three"] {
            std::fs::write(&new, text).unwrap();
            std::fs::write(mark(&new), "[ZoneTransfer]\r\nZoneId=3").unwrap();
            swap(&new, &program).unwrap();
            assert_eq!(std::fs::read_to_string(&program).unwrap(), text);
            assert!(std::fs::read(mark(&program)).is_err(), "warned of again");
        }
        let folder = program.parent().unwrap();
        let count = || std::fs::read_dir(folder).unwrap().count();
        // Whoever puts back the one before still finds it.
        assert_eq!(count(), 3);
        clear(folder);
        assert_eq!(count(), 1);
        let mine = [
            "Cove before.exe",
            "Cove before 2026.exe",
            "Cove before the exam.exe",
            "Cove new.exe",
        ];
        for name in mine {
            std::fs::write(folder.join(name), "the reader's own").unwrap();
        }
        std::fs::write(&new, "four").unwrap();
        let before = swap(&new, &program).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(before).unwrap(), "three");
        clear(folder);
        assert_eq!(count(), 1 + mine.len());
        assert_eq!(std::fs::read_to_string(&program).unwrap(), "four");
        for name in mine {
            let kept = std::fs::read_to_string(folder.join(name)).unwrap();
            assert_eq!(kept, "the reader's own", "{name}");
        }
    }

    #[test]
    fn the_licenses_go_beside_the_program() {
        let folder = tempfile::tempdir().unwrap();
        // Once more over those of the version before.
        for _ in 0..2 {
            write_licenses(folder.path()).unwrap();
            let text = std::fs::read_to_string(folder.path().join(LICENSES)).unwrap();
            for name in ["MuPDF", "libheif", "libde265", "FreeType", "Roboto Flex"] {
                assert!(text.contains(name), "{name}");
            }
            assert!(text.ends_with('\n'));
        }
    }

    #[test]
    fn a_shortcut_that_is_not_coves_keeps_its_name() {
        let home = tempfile::tempdir().unwrap();
        let places = Places {
            folder: home.path().join("Programs"),
            link: home.path().join("Cove.lnk"),
        };
        std::fs::create_dir(&places.folder).unwrap();
        let program = places.folder.join(PROGRAM);
        std::fs::write(&program, "MZ").unwrap();
        let named = || shortcut(&places, &program);
        let make = |to: &Path| shell::shortcut(&named().unwrap(), to, "", NAME);
        // Its own is made anew under the one name.
        make(&program).unwrap();
        assert_eq!(named().as_ref(), Some(&places.link));
        // Another program called Cove, whose own file has since gone.
        let other = home.path().join("Elsewhere").join(PROGRAM);
        for number in 2..=10 {
            make(&other).unwrap();
            let next = places.link.with_file_name(format!("Cove {number}.lnk"));
            assert_eq!(named(), (number < 10).then_some(next));
        }
        assert_eq!(shell::leads_to(&places.link), Some(other.clone()));
        // Cove goes, with each of its own and none of the others.
        std::fs::remove_file(&places.link).unwrap();
        make(&program).unwrap();
        let fifth = places.link.with_file_name("Cove 5.lnk");
        shell::shortcut(&fifth, &program, "", NAME).unwrap();
        remove_shortcuts(&places, &program);
        let left: Vec<_> = shortcuts(&places).filter(|link| link.exists()).collect();
        assert_eq!(left.len(), 7);
        assert!(
            left.iter()
                .all(|link| shell::leads_to(link).as_ref() == Some(&other))
        );
    }

    #[test]
    fn another_program_called_cove_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join(PROGRAM);
        only_over_cove(&program).unwrap();
        std::fs::write(&program, "MZ, a music player").unwrap();
        assert!(only_over_cove(&program).is_err());
        let ours = "MZ Built on prev by Scramble Tools.";
        let ours: Vec<u8> = ours.encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::write(&program, ours).unwrap();
        only_over_cove(&program).unwrap();
    }

    #[test]
    fn removing_the_program_leaves_a_folder_that_holds_anything_else() {
        for own in [None, Some("Grades.pdf")] {
            let home = tempfile::tempdir().unwrap();
            let folder = home.path().join("Cove & more (1)");
            std::fs::create_dir(&folder).unwrap();
            let program = folder.join(PROGRAM);
            std::fs::write(&program, "MZ").unwrap();
            if let Some(name) = own {
                std::fs::write(folder.join(name), "mine").unwrap();
            }
            prev_windows::system::remove_later(&program).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while (program.exists() || own.is_none() && folder.exists())
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            assert!(!program.exists());
            assert_eq!(folder.exists(), own.is_some());
            assert!(own.is_none_or(|name| folder.join(name).exists()));
        }
    }

    #[test]
    fn a_program_in_use_can_still_be_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join(PROGRAM);
        let root = prev_windows::files::system_root();
        std::fs::copy(root.join(r"System32\PING.EXE"), &program).unwrap();
        let mut running = std::process::Command::new(&program)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let new = folder.path().join("download.exe");
        std::fs::write(&new, "new").unwrap();
        let swapped = swap(&new, &program);
        let _ = running.kill();
        let _ = running.wait();
        swapped.unwrap();
        assert_eq!(std::fs::read_to_string(&program).unwrap(), "new");
    }

    #[test]
    fn only_the_download_offers_to_install() {
        assert!(is_setup(Path::new(r"C:\Downloads\Cove Setup (1).exe")));
        assert!(!is_setup(Path::new(r"C:\Programs\Cove\Cove.exe")));
    }
}
