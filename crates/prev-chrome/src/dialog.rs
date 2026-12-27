//! macOS native file dialogs (through rfd).

use std::path::PathBuf;

use rfd::AsyncFileDialog;

use crate::filetype;

const PDF: &[&str] = &["pdf"];
const SVG: &[&str] = &["svg", "svgz"];

/// Every photo type Cove opens, so the dialog never greys one out.
fn photos() -> Vec<&'static str> {
    let others = [PDF, SVG, filetype::MARKDOWN_EXTENSIONS].concat();
    let types = filetype::EXTENSIONS.iter().copied();
    types.filter(|ext| !others.contains(ext)).collect()
}

/// The folder the last dialog ended in, where the next one starts;
/// Documents until then, rather than wherever prev was started from.
static LAST_FOLDER: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn starting(dialog: AsyncFileDialog) -> AsyncFileDialog {
    let last = LAST_FOLDER
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    let folder = last.or_else(|| {
        prev_store::paths::home()
            .map(|home| home.join("Documents"))
            .filter(|documents| documents.is_dir())
    });
    match folder {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    }
}

fn remember(path: &std::path::Path) {
    let folder = if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    };
    if let Some(folder) = folder {
        *LAST_FOLDER
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(folder.to_path_buf());
    }
}

/// Asks the user for files to open. Cancelling yields an empty list.
pub async fn open_files() -> Result<Vec<PathBuf>, String> {
    pick_documents(true).await
}

pub async fn open_selection(folder: bool) -> Result<Vec<PathBuf>, String> {
    if folder {
        Ok(choose_folder("Open Folder".into(), None)
            .await?
            .into_iter()
            .collect())
    } else {
        open_files().await
    }
}

pub async fn open_split_file() -> Result<Vec<PathBuf>, String> {
    pick_documents(false).await
}

async fn pick_documents(multiple: bool) -> Result<Vec<PathBuf>, String> {
    let photos = photos();
    let all: Vec<&str> = [PDF, &photos, SVG, filetype::MARKDOWN_EXTENSIONS].concat();
    let picker = starting(AsyncFileDialog::new())
        .set_title(crate::fl!("dialog-open"))
        .add_filter(crate::fl!("dialog-filter-all"), &all)
        .add_filter(crate::fl!("dialog-filter-pdf"), PDF)
        .add_filter(crate::fl!("dialog-filter-images"), &photos)
        .add_filter(crate::fl!("dialog-filter-svg"), SVG)
        .add_filter(
            crate::fl!("dialog-filter-markdown"),
            filetype::MARKDOWN_EXTENSIONS,
        );
    let files = if multiple {
        picker.pick_files().await
    } else {
        picker.pick_file().await.map(|file| vec![file])
    };
    let files: Vec<PathBuf> = files
        .unwrap_or_default()
        .iter()
        .map(|file| file.path().to_path_buf())
        .collect();
    if let Some(first) = files.first() {
        remember(first);
    }
    Ok(files)
}

/// Asks for a folder, starting in `current`. Cancelling yields `None`.
pub async fn choose_folder(
    title: String,
    current: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    let mut dialog = starting(AsyncFileDialog::new()).set_title(title);
    if let Some(current) = current {
        dialog = dialog.set_directory(current);
    }
    Ok(dialog
        .pick_folder()
        .await
        .map(|folder| folder.path().to_path_buf()))
}

/// Asks where to save a file, suggesting `name`. Cancelling yields `None`.
pub async fn save_file(title: String, name: String) -> Result<Option<PathBuf>, String> {
    save_file_in(title, name, None).await
}

/// Asks where to save a file, suggesting `name` in `folder`. Cancelling
/// yields `None`.
pub async fn save_file_in(
    title: String,
    name: String,
    folder: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    let mut dialog = starting(AsyncFileDialog::new())
        .set_title(title)
        .set_file_name(name);
    if let Some(folder) = folder {
        dialog = dialog.set_directory(folder);
    }
    let path = dialog
        .save_file()
        .await
        .map(|file| file.path().to_path_buf());
    if let Some(path) = &path {
        remember(path);
    }
    Ok(path)
}

/// What `save_file_with_menus` gives.
pub type SavedWithMenus = (PathBuf, Vec<()>);

/// `save_file_in` as the photo window still calls it, from when the dialog
/// could hold menus.
pub async fn save_file_with_menus(
    title: String,
    name: String,
    folder: Option<PathBuf>,
    _menus: Vec<()>,
) -> Result<Option<SavedWithMenus>, String> {
    let path = save_file_in(title, name, folder).await?;
    Ok(path.map(|path| (path, Vec::new())))
}

/// Converts a local `file://` URI to a path, decoding percent escapes.
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut input = path.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = input
                .next()
                .and_then(|digit| (digit as char).to_digit(16))?;
            let low = input
                .next()
                .and_then(|digit| (digit as char).to_digit(16))?;
            bytes.push((high * 16 + low) as u8);
        } else {
            bytes.push(byte);
        }
    }
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_offers_every_photo_cove_opens_and_nothing_else_as_a_photo() {
        let photos = photos();
        for missed in [
            "jpe", "jfif", "3fr", "dcr", "erf", "iiq", "kdc", "mef", "mos", "mrw", "rwl",
        ] {
            assert!(photos.contains(&missed), "{missed} is greyed out");
        }
        for ext in filetype::EXTENSIONS {
            let photo = !["pdf", "svg", "svgz"].contains(ext)
                && !filetype::MARKDOWN_EXTENSIONS.contains(ext);
            assert_eq!(photos.contains(ext), photo, "{ext}");
        }
    }

    #[test]
    fn decodes_file_uris() {
        assert_eq!(
            file_uri_to_path("file:///Users/me/a%20b.pdf"),
            Some(PathBuf::from("/Users/me/a b.pdf"))
        );
        assert_eq!(
            file_uri_to_path("file://localhost/tmp/x.png"),
            Some(PathBuf::from("/tmp/x.png"))
        );
        assert_eq!(
            file_uri_to_path("file:///tmp/%C3%A9t%C3%A9.jpg"),
            Some(PathBuf::from("/tmp/été.jpg"))
        );
        assert_eq!(file_uri_to_path("file://server/share/x.pdf"), None);
        assert_eq!(file_uri_to_path("https://example.com/x.pdf"), None);
        assert_eq!(file_uri_to_path("file:///bad%zz"), None);
        assert_eq!(file_uri_to_path("file:///cut%4"), None);
    }
}
