//! The signature library: images of the user's signatures, kept for reuse
//! in the folder the settings name (`signatures` in Cove's own folder by
//! default), one PNG each plus an index with their descriptions, in the
//! order they were made.

use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{atomic, paths};

const INDEX: &str = "index.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// File name of the PNG inside the library folder.
    pub file: String,
    /// What the user called it, such as "Full name" or "Initials".
    pub description: String,
    /// Seconds since the Unix epoch.
    pub created: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Index {
    #[serde(default, rename = "signature")]
    signatures: Vec<Signature>,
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
        crate::read_toml(&self.folder.join(INDEX))
    }

    fn index(&self) -> Index {
        self.read_index_for_update().unwrap_or_default()
    }

    fn save_index(&self, index: &Index) -> io::Result<()> {
        let text = toml::to_string(index).map_err(io::Error::other)?;
        atomic::write(&self.folder.join(INDEX), text.as_bytes())
    }

    /// Signatures whose image is present, oldest first.
    pub fn list(&self) -> Vec<Signature> {
        self.index()
            .signatures
            .into_iter()
            .filter(|signature| self.folder.join(&signature.file).is_file())
            .collect()
    }

    pub fn path_of(&self, signature: &Signature) -> PathBuf {
        self.folder.join(&signature.file)
    }

    pub fn read(&self, signature: &Signature) -> io::Result<Vec<u8>> {
        std::fs::read(self.path_of(signature))
    }

    /// Stores a PNG under `description`.
    pub fn add(&self, description: &str, png: &[u8]) -> io::Result<Signature> {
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
        atomic::write(&picture, png)?;
        let written = atomic::FileIdentity::of_path(&picture)?;
        let signature = Signature {
            file,
            description: description.trim().to_owned(),
            created,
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
        index.signatures.retain(|kept| kept.file != signature.file);
        self.save_index(&index)?;
        match std::fs::remove_file(self.folder.join(&signature.file)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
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
