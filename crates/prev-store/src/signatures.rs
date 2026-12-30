//! The signature library: images of the user's signatures, kept for reuse
//! in the folder the settings name (`signatures` in Cove's own folder by
//! default), one PNG each plus an index with their descriptions, in the
//! order they were made.

use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{atomic, list, paths};

const INDEX: &str = "index.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// File name of the PNG inside the library folder.
    #[serde(deserialize_with = "crate::plain_name")]
    pub file: String,
    /// What the user called it, such as "Full name" or "Initials".
    pub description: String,
    /// Seconds since the Unix epoch.
    pub created: u64,
    /// The size of a typed name's letters in its picture, in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letters: Option<u32>,
}

const KEY: &str = "signature";

#[derive(Default)]
struct Index {
    signatures: Vec<Signature>,
    rest: list::Rest,
}

pub struct SignatureStore {
    folder: PathBuf,
}

impl SignatureStore {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn default_location() -> Option<Self> {
        paths::locations().map(|locations| Self::new(locations.signatures))
    }

    fn read_index_for_update(&self) -> io::Result<Index> {
        let (signatures, rest) = list::read(&self.folder.join(INDEX), KEY)?;
        Ok(Index { signatures, rest })
    }

    fn index(&self) -> Index {
        self.read_index_for_update().unwrap_or_default()
    }

    fn save_index(&self, index: &Index) -> io::Result<()> {
        let path = self.folder.join(INDEX);
        list::write(&path, KEY, &index.signatures, &index.rest)
    }

    /// Signatures whose image is present, oldest first.
    pub fn list(&self) -> Vec<Signature> {
        self.index()
            .signatures
            .into_iter()
            .filter(|signature| self.folder.join(&signature.file).is_file())
            .inspect(|signature| self.keep_to_owner(signature))
            .collect()
    }

    /// Earlier versions wrote these pictures as they write any file.
    fn keep_to_owner(&self, signature: &Signature) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.path_of(signature);
        let shared = std::fs::symlink_metadata(&path)
            .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o077 != 0);
        if shared {
            paths::refuse_real_folder_in_tests(&path);
            let _ = std::fs::set_permissions(&path, PermissionsExt::from_mode(atomic::PRIVATE));
        }
    }

    pub fn path_of(&self, signature: &Signature) -> PathBuf {
        self.folder.join(&signature.file)
    }

    pub fn read(&self, signature: &Signature) -> io::Result<Vec<u8>> {
        std::fs::read(self.path_of(signature))
    }

    /// Stores a PNG under `description`.
    pub fn add(&self, description: &str, png: &[u8]) -> io::Result<Signature> {
        self.add_typed(description, png, None)
    }

    /// As [`Self::add`], for a typed name with letters of this size.
    pub fn add_typed(
        &self,
        description: &str,
        png: &[u8],
        letters: Option<u32>,
    ) -> io::Result<Signature> {
        // Before anything is made, even the folder.
        paths::refuse_real_folder_in_tests(&self.folder);
        std::fs::create_dir_all(&self.folder)?;
        let _lock = crate::catalog_lock(&self.folder.join(INDEX))?;
        let mut index = self.read_index_for_update()?;
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let mut sequence = index.signatures.len();
        let file = loop {
            let candidate = format!("{created}-{sequence}.png");
            if !self.folder.join(&candidate).exists() {
                break candidate;
            }
            sequence += 1;
        };
        let picture = self.folder.join(&file);
        atomic::write_private(&picture, png)?;
        let written = atomic::FileIdentity::of_path(&picture)?;
        let signature = Signature {
            file,
            description: description.trim().to_owned(),
            created,
            letters,
        };
        index.signatures.push(signature.clone());
        if let Err(error) = self.save_index(&index) {
            let _ = atomic::take_back(&picture, &written);
            return Err(error);
        }
        Ok(signature)
    }

    pub fn remove(&self, signature: &Signature) -> io::Result<()> {
        paths::refuse_real_folder_in_tests(&self.folder);
        let _lock = crate::catalog_lock(&self.folder.join(INDEX))?;
        let mut index = self.read_index_for_update()?;
        // First the picture: one no list names could not be found again.
        match std::fs::remove_file(self.path_of(signature)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        index.signatures.retain(|kept| kept.file != signature.file);
        self.save_index(&index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_lists_and_removes() {
        let dir = tempfile::tempdir().unwrap();
        let store = SignatureStore::new(dir.path().join("signatures"));
        assert!(store.list().is_empty());
        let full = store.add(" Full name ", b"png one").unwrap();
        let initials = store.add("Initials", b"png two").unwrap();
        let listed = store.list();
        assert_eq!(listed, vec![full.clone(), initials.clone()]);
        assert_eq!(listed[0].description, "Full name");
        assert_eq!(store.read(&initials).unwrap(), b"png two");
        store.remove(&full).unwrap();
        assert_eq!(store.list(), vec![initials]);
    }

    #[test]
    fn a_picture_that_could_not_be_deleted_stays_in_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let store = SignatureStore::new(dir.path().to_path_buf());
        let kept = store.add("Full name", b"png one").unwrap();
        let lock = |flag: &str| {
            let mut chflags = std::process::Command::new("/usr/bin/chflags");
            let done = chflags.arg(flag).arg(store.path_of(&kept)).status();
            assert!(done.unwrap().success());
        };
        lock("uchg");
        let refused = store.remove(&kept);
        lock("nouchg");
        assert!(refused.is_err());
        assert_eq!(store.list(), std::slice::from_ref(&kept));
        store.remove(&kept).unwrap();
        assert!(!store.path_of(&kept).exists() && store.list().is_empty());
    }

    #[test]
    fn missing_images_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let store = SignatureStore::new(dir.path().to_path_buf());
        let signature = store.add("Gone", b"png").unwrap();
        std::fs::remove_file(store.path_of(&signature)).unwrap();
        assert!(store.list().is_empty());
    }

    #[test]
    fn unreadable_index_is_not_overwritten_on_add_or_remove() {
        let dir = tempfile::tempdir().unwrap();
        let store = SignatureStore::new(dir.path().to_path_buf());
        let kept = store.add("Full name", b"png one").unwrap();
        let index_path = dir.path().join(INDEX);
        let corrupt = "[[signature]\nbroken = ";
        std::fs::write(&index_path, corrupt).unwrap();

        assert!(store.add("Initials", b"png two").is_err());
        assert_eq!(std::fs::read_to_string(&index_path).unwrap(), corrupt);

        assert!(store.remove(&kept).is_err());
        assert_eq!(std::fs::read_to_string(&index_path).unwrap(), corrupt);
        assert!(store.path_of(&kept).is_file());
    }
}
