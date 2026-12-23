//! Which program opens a kind of file. Windows keeps that choice to the
//! reader: a program says what it can open, and the reader picks it in
//! Settings.

use crate::registry::{remove, remove_tree, set};
use crate::{Wide, com};
use std::io;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{
    ASSOCF_NOTRUNCATE, ASSOCSTR_EXECUTABLE, AssocQueryStringW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    SHChangeNotify,
};
use windows::core::{PWSTR, w};

/// A kind of file: what Explorer calls it, and its endings without a dot.
pub struct Kind {
    /// Names it in the registry, after [`Program::id`].
    pub id: &'static str,
    pub name: String,
    pub endings: Vec<&'static str>,
}

/// What Windows is told about the program.
pub struct Program<'a> {
    /// What all its entries are kept under, which must be its alone.
    pub id: &'a str,
    /// Its name in Settings.
    pub name: &'a str,
    pub about: &'a str,
    pub path: &'a Path,
    pub kinds: &'a [Kind],
}

fn class(program: &str, kind: &Kind) -> String {
    format!("{program}.{}", kind.id)
}

/// Tells Windows, for this reader only, that the program opens these kinds,
/// so it is offered under Open with and in Settings. No default changes.
pub fn register(program: &Program) -> io::Result<()> {
    let exe = crate::files::plain(program.path)
        .to_string_lossy()
        .into_owned();
    let command = format!("\"{exe}\" \"%1\"");
    let abilities = format!(r"Software\{}\Capabilities", program.id);
    let icon = format!("\"{exe}\",0");
    set(&abilities, Some("ApplicationName"), program.name)?;
    set(&abilities, Some("ApplicationDescription"), program.about)?;
    set(&abilities, Some("ApplicationIcon"), &icon)?;
    for kind in program.kinds {
        let class = class(program.id, kind);
        let key = format!(r"Software\Classes\{class}");
        set(&key, None, &kind.name)?;
        set(&key, Some("AppUserModelID"), program.id)?;
        set(&format!(r"{key}\DefaultIcon"), None, &icon)?;
        set(&format!(r"{key}\shell\open\command"), None, &command)?;
        for ending in &kind.endings {
            set(
                &format!(r"{abilities}\FileAssociations"),
                Some(&format!(".{ending}")),
                &class,
            )?;
            set(
                &format!(r"Software\Classes\.{ending}\OpenWithProgids"),
                Some(&class),
                "",
            )?;
        }
    }
    set(
        r"Software\RegisteredApplications",
        Some(program.id),
        &abilities,
    )?;
    changed();
    Ok(())
}

/// Takes back all [`register`] said.
pub fn forget(program: &Program) -> io::Result<()> {
    for kind in program.kinds {
        let class = class(program.id, kind);
        for ending in &kind.endings {
            remove(
                &format!(r"Software\Classes\.{ending}\OpenWithProgids"),
                &class,
            );
        }
        remove_tree(&format!(r"Software\Classes\{class}"))?;
    }
    remove(r"Software\RegisteredApplications", program.id);
    remove_tree(&format!(r"Software\{}", program.id))?;
    changed();
    Ok(())
}

/// Explorer reads the kinds, and their icons, again.
fn changed() {
    // SAFETY: takes no pointers for this event.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// The program that opens files with this ending now.
pub fn opens(ending: &str) -> Option<PathBuf> {
    let _com = com::ready();
    let ending = Wide::new(format!(".{ending}"));
    let mut path = vec![0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the room has the length given, and the names outlive the call.
    unsafe {
        AssocQueryStringW(
            ASSOCF_NOTRUNCATE,
            ASSOCSTR_EXECUTABLE,
            ending.as_ptr(),
            w!("open"),
            Some(PWSTR(path.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()
    .ok()?;
    let end = path.iter().position(|&unit| unit == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&path[..end])))
}

/// Opens Settings where the reader picks which kinds the program opens.
pub fn choose(program: &str) -> io::Result<()> {
    let page = format!("ms-settings:defaultapps?registeredAppUser={program}");
    crate::share::open_with(Path::new(&page), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::text as setting;

    #[test]
    fn a_program_can_say_what_it_opens_and_take_it_back() {
        let exe = std::env::current_exe().unwrap();
        let kinds = [Kind {
            id: "Probe",
            name: "Probe file".into(),
            endings: vec!["coveprobe"],
        }];
        let program = Program {
            id: "CoveProbe",
            name: "A probe",
            about: "A test",
            path: &exe,
            kinds: &kinds,
        };
        register(&program).unwrap();
        let abilities = r"Software\CoveProbe\Capabilities";
        assert_eq!(
            setting(r"Software\RegisteredApplications", "CoveProbe").as_deref(),
            Some(abilities)
        );
        assert_eq!(
            setting(&format!(r"{abilities}\FileAssociations"), ".coveprobe").as_deref(),
            Some("CoveProbe.Probe")
        );
        let command = setting(r"Software\Classes\CoveProbe.Probe\shell\open\command", "").unwrap();
        assert!(
            command.ends_with("\" \"%1\"") && command.contains(".exe"),
            "{command}"
        );
        forget(&program).unwrap();
        assert_eq!(
            setting(r"Software\RegisteredApplications", "CoveProbe"),
            None
        );
        assert_eq!(
            setting(r"Software\Classes\CoveProbe.Probe\shell\open\command", ""),
            None
        );
        assert!(opens("txt").is_some());
    }
}
