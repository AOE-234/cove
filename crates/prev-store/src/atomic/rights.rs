//! Who may read a list that moved to another place.
use super::*;
use std::os::unix::fs::PermissionsExt as _;

/// A new file at `to` for what `from` holds, open to nobody `from` is not
/// open to.
pub(crate) fn write_new_beside(from: &Path, to: &Path, contents: &[u8]) -> io::Result<()> {
    let mode = fs::metadata(from)?.permissions().mode() & 0o777;
    create_new(to, contents, Some(&|_| Ok(())), true, mode).map(drop)
}

/// Before anything from `from` goes into the file at `to`, new or there.
pub(crate) fn narrow_to(from: &Path, to: &Path) -> io::Result<()> {
    let allowed = fs::metadata(from)?.permissions().mode() & 0o777;
    match fs::metadata(to) {
        Ok(there) => {
            let mode = there.permissions().mode() & 0o777;
            if mode & !allowed != 0 {
                fs::set_permissions(to, fs::Permissions::from_mode(mode & allowed))?;
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => write_new_beside(from, to, b""),
        Err(error) => Err(error),
    }
}
