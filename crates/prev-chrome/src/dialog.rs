//! macOS native file dialogs (through rfd). Call these while handling what the
//! reader did: each notes the window in front at once, and its panel hangs
//! there even if another window has come forward by the time it opens.

use std::path::PathBuf;

use rfd::AsyncFileDialog;

use crate::filetype;
use crate::native_macos::FrontWindow;

type Answer<T> = Result<T, String>;

const PDF: &[&str] = &["pdf"];
const SVG: &[&str] = &["svg", "svgz"];

/// Every photo type Cove opens, so the dialog never greys one out.
pub(crate) fn photos() -> Vec<&'static str> {
    let others = [PDF, SVG, filetype::MARKDOWN_EXTENSIONS].concat();
    let types = filetype::EXTENSIONS.iter().copied();
    types.filter(|ext| !others.contains(ext)).collect()
}

/// The folder the last dialog ended in, where the next one starts;
/// Documents until then, rather than wherever prev was started from.
static LAST_FOLDER: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn starting(front: Option<&FrontWindow>) -> AsyncFileDialog {
    let dialog = hanging(front);
    match first_folder() {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    }
}

fn hanging(front: Option<&FrontWindow>) -> AsyncFileDialog {
    match front {
        Some(window) => AsyncFileDialog::new().set_parent(window),
        None => AsyncFileDialog::new(),
    }
}

fn first_folder() -> Option<PathBuf> {
    let last = LAST_FOLDER
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    last.or_else(|| {
        prev_store::paths::home()
            .map(|home| home.join("Documents"))
            .filter(|documents| documents.is_dir())
    })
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
pub fn open_files() -> impl Future<Output = Answer<Vec<PathBuf>>> + Send {
    pick_documents(FrontWindow::now(), true)
}

pub fn open_selection(folder: bool) -> impl Future<Output = Answer<Vec<PathBuf>>> + Send {
    let front = FrontWindow::now();
    async move {
        if folder {
            let chosen = pick_folder(front, "Open Folder".into(), None).await?;
            Ok(opened(chosen))
        } else {
            pick_documents(front, true).await
        }
    }
}

/// Not for a folder chosen in Settings: no document is opened from there.
fn opened(folder: Option<PathBuf>) -> Vec<PathBuf> {
    folder.iter().for_each(|folder| remember(folder));
    folder.into_iter().collect()
}

pub fn open_split_file() -> impl Future<Output = Answer<Vec<PathBuf>>> + Send {
    pick_documents(FrontWindow::now(), false)
}

/// Asks for one app, or for several. Cancelling yields an empty list.
pub fn choose_apps(title: String, several: bool) -> impl Future<Output = Vec<PathBuf>> + Send {
    let front = FrontWindow::now();
    async move {
        let picker = hanging(front.as_ref())
            .set_title(title)
            .set_directory("/Applications")
            .add_filter("Applications", &["app"]);
        pick(front, picker, several).await
    }
}

async fn pick(front: Option<FrontWindow>, picker: AsyncFileDialog, several: bool) -> Vec<PathBuf> {
    let files = if several {
        let asked = picker.pick_files();
        drop(front);
        asked.await.unwrap_or_default()
    } else {
        let asked = picker.pick_file();
        drop(front);
        asked.await.into_iter().collect()
    };
    let paths = files.iter().map(|file| file.path().to_path_buf());
    paths.collect()
}

async fn pick_documents(front: Option<FrontWindow>, several: bool) -> Answer<Vec<PathBuf>> {
    let photos = photos();
    let all: Vec<&str> = [PDF, &photos, SVG, filetype::MARKDOWN_EXTENSIONS].concat();
    let picker = starting(front.as_ref())
        .set_title(crate::fl!("dialog-open"))
        .add_filter(crate::fl!("dialog-filter-all"), &all)
        .add_filter(crate::fl!("dialog-filter-pdf"), PDF)
        .add_filter(crate::fl!("dialog-filter-images"), &photos)
        .add_filter(crate::fl!("dialog-filter-svg"), SVG)
        .add_filter(
            crate::fl!("dialog-filter-markdown"),
            filetype::MARKDOWN_EXTENSIONS,
        );
    let files = pick(front, picker, several).await;
    if let Some(first) = files.first() {
        remember(first);
    }
    Ok(files)
}

/// Asks for a folder, starting in `current`. Cancelling yields `None`.
pub fn choose_folder(
    title: String,
    current: Option<PathBuf>,
) -> impl Future<Output = Answer<Option<PathBuf>>> + Send {
    pick_folder(FrontWindow::now(), title, current)
}

async fn pick_folder(
    front: Option<FrontWindow>,
    title: String,
    current: Option<PathBuf>,
) -> Answer<Option<PathBuf>> {
    let mut dialog = starting(front.as_ref()).set_title(title);
    if let Some(current) = current {
        dialog = dialog.set_directory(current);
    }
    let asked = dialog.pick_folder();
    drop(front);
    Ok(asked.await.map(|folder| folder.path().to_path_buf()))
}

/// Asks where to save a file, suggesting `name`. Cancelling yields `None`.
pub fn save_file(
    title: String,
    name: String,
) -> impl Future<Output = Answer<Option<PathBuf>>> + Send {
    save_file_in(title, name, None)
}

/// Asks where to save a file, suggesting `name` in `folder`. Cancelling
/// yields `None`.
pub fn save_file_in(
    title: String,
    name: String,
    folder: Option<PathBuf>,
) -> impl Future<Output = Answer<Option<PathBuf>>> + Send {
    let front = FrontWindow::now();
    async move {
        let mut dialog = starting(front.as_ref())
            .set_title(title)
            .set_file_name(name);
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        let asked = dialog.save_file();
        drop(front);
        let path = asked.await.map(|file| file.path().to_path_buf());
        if let Some(path) = &path {
            remember(path);
        }
        Ok(path)
    }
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
    fn the_next_panel_starts_in_the_folder_opened_last() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_path_buf();
        assert_eq!(opened(Some(folder.clone())), std::slice::from_ref(&folder));
        assert_eq!(first_folder(), Some(folder.clone()));
        assert!(opened(None).is_empty());
        assert_eq!(first_folder(), Some(folder));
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
