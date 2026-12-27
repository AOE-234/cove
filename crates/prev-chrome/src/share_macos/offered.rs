//! What the Share menu offers.

use super::*;

pub(super) type Document = (usize, PathBuf, ShareStatus);

/// `document` is the front window's file, as the app last reported it. `photo`
/// is there while the button presents a rendered photo instead of its original.
#[derive(Default)]
pub(super) struct Offered {
    pub(super) document: Option<Document>,
    pub(super) photo: Option<(Document, PhotoFolder)>,
}

impl Offered {
    pub(super) fn front(&self) -> Option<&Document> {
        match &self.photo {
            Some((copy, _)) => Some(copy),
            None => self.document.as_ref(),
        }
    }

    /// Takes the app's report, which can come while a photo is presented.
    /// True when it changes what the menu offers.
    pub(super) fn report(&mut self, target: Option<(usize, &Path, ShareStatus)>) -> bool {
        let known = self.document.as_ref();
        if known.map(|(surface, path, status)| (*surface, path.as_path(), *status)) == target {
            return false;
        }
        self.document = target.map(|(surface, path, status)| (surface, path.to_owned(), status));
        self.photo.is_none()
    }
}
