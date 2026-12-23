//! Makes Cove the program that opens the common file types. Windows keeps
//! that choice to the reader: Cove says what it can open, and Settings
//! shows the page where they pick it.

use std::io;
use std::path::Path;

use prev_windows::associations::{self, Kind, Program};

/// What changing the default did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Settings opened, for the reader to choose.
    Asked,
}

/// Why Cove could not become the default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Other(String),
}

/// How many of the file types the button covers Cove opens now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub set: usize,
    pub total: usize,
}

/// Cove's name in Settings, and in the installer.
pub const NAME: &str = "Cove";

/// What Windows keeps Cove's entries under. Others may be called Cove too.
pub const ID: &str = "AOE234.Cove";

/// The types the button is about: PDF and the usual photo formats.
const TYPES: [&str; 8] = ["pdf", "png", "jpg", "heic", "gif", "tif", "webp", "avif"];

/// All Cove offers to open.
fn kinds() -> Vec<Kind> {
    let class = |ending: &str| match ending {
        "pdf" => 0,
        "svg" | "svgz" => 2,
        ending if crate::filetype::MARKDOWN_EXTENSIONS.contains(&ending) => 3,
        _ => 1,
    };
    let names = [
        ("Pdf", "PDF Document"),
        ("Picture", "Picture"),
        ("Drawing", "SVG Drawing"),
        ("Markdown", "Markdown Document"),
    ];
    let every = crate::filetype::EXTENSIONS;
    (0..)
        .zip(names)
        .map(|(at, (id, name))| Kind {
            id,
            name: name.into(),
            endings: every
                .iter()
                .copied()
                .filter(|ending| class(ending) == at)
                .collect(),
        })
        .collect()
}

/// What Windows is told about the Cove at `path`.
fn program<T>(path: &Path, tell: impl FnOnce(&Program) -> T) -> T {
    let kinds = kinds();
    let about = "Reads and marks up PDFs, photos and Markdown";
    tell(&Program {
        id: ID,
        name: NAME,
        about,
        path,
        kinds: &kinds,
    })
}

/// Offers the Cove at `path` for its file types: in Settings, and under
/// Open with.
pub fn register_program(path: &Path) -> io::Result<()> {
    program(path, associations::register)
}

/// Takes back all [`register_program`] said.
pub fn forget_program(path: &Path) -> io::Result<()> {
    program(path, associations::forget)
}

/// Opens Settings at Cove's page. Blocks briefly; run it off the interface
/// thread.
pub async fn make_default() -> Result<Outcome, Failure> {
    std::env::current_exe()
        .and_then(|own| register_program(&own))
        .and_then(|()| associations::choose(ID))
        .map(|()| Outcome::Asked)
        .map_err(|error| Failure::Other(error.to_string()))
}

/// How many of the file types Cove opens now.
pub async fn status() -> Option<Status> {
    let own = std::env::current_exe().ok()?;
    let own = own.file_name()?;
    let opened = |ending: &&&str| {
        associations::opens(ending).is_some_and(|exe| {
            exe.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(own))
        })
    };
    let set = TYPES.iter().filter(opened).count();
    Some(Status {
        set,
        total: TYPES.len(),
    })
}

#[cfg(test)]
#[test]
fn every_kind_of_file_cove_opens_is_offered_once() {
    let kinds = kinds();
    let mut offered: Vec<_> = kinds.iter().flat_map(|kind| kind.endings.clone()).collect();
    assert_eq!(kinds[0].endings, ["pdf"]);
    assert!(kinds[1].endings.contains(&"heic") && kinds[3].endings.contains(&"md"));
    let mut every = crate::filetype::EXTENSIONS.to_vec();
    offered.sort();
    every.sort();
    assert_eq!(offered, every);
}
