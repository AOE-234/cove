//! A short text file of one-line records that only this user can read.
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// Opens the file for adding lines, cut to its newest `kept`.
pub fn open(path: &Path, kept: usize) -> io::Result<File> {
    crate::paths::refuse_real_folder_in_tests(path);
    let lines = crate::paths::read_regular(path, 1 << 20).unwrap_or_default();
    let lines = String::from_utf8_lossy(&lines);
    let extra = lines.lines().count().saturating_sub(kept);
    // O_NOFOLLOW on macOS.
    let mut options = OpenOptions::new();
    options.create(true).mode(0o600).custom_flags(0x0100);
    let mut file = options.append(true).open(path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    if extra > 0 {
        file.set_len(0)?;
        for line in lines.lines().skip(extra) {
            writeln!(file, "{line}")?;
        }
    }
    Ok(file)
}
