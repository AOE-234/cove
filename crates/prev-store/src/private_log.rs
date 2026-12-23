//! A short text file of one-line records that only this user can read.
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Opens the file for adding lines, cut to its newest `kept`.
pub fn open(path: &Path, kept: usize) -> io::Result<File> {
    crate::paths::refuse_real_folder_in_tests(path);
    let lines = crate::paths::read_regular(path, 1 << 20).unwrap_or_default();
    let lines = String::from_utf8_lossy(&lines);
    let extra = lines.lines().count().saturating_sub(kept);
    let mut options = OpenOptions::new();
    crate::paths::no_follow(options.create(true));
    let mut file = options.append(true).open(path)?;
    if extra > 0 {
        // A file opened for adding lines alone cannot be cut there.
        crate::paths::no_follow(OpenOptions::new().write(true))
            .open(path)?
            .set_len(0)?;
        for line in lines.lines().skip(extra) {
            writeln!(file, "{line}")?;
        }
    }
    Ok(file)
}
