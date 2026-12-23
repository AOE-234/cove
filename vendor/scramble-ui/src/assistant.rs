//! The assistant's models, in a file of their own that a running Cove hears
//! of when another copy of Cove changes it. Each model's API key is in
//! Windows' Credential Manager, under [`credential_service`].
//!
//! The file is `scramble\assistant.toml`, beside Cove's own folder.
//! Development builds use `assistant-dev.toml` there, so they never disturb
//! the installed app. Which model is in use is one of Cove's settings.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// How often [`changes`] looks at the file.
const POLL: Duration = Duration::from_secs(1);

const HEADER: &str = "\
# The assistant's models. Their API keys are in Credential Manager, not here.

";

/// A model the assistant can use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Model {
    /// Names the model, and the key kept for it alone.
    pub id: String,
    /// `anthropic`, `open-ai`, `gemini`, `ollama` or `open-ai-compatible`.
    pub provider: String,
    pub model: String,
    /// The server's address, for a local or compatible server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// How much a local model reads at once, in tokens, when the app sets
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u32>,
    /// The provider's name for the model, when it gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether the model sees pictures, when the provider said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    /// Settings a newer app added, kept as they are.
    #[serde(flatten)]
    pub other: toml::Table,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Shared {
    #[serde(default)]
    models: Vec<Model>,
    /// What a newer app added, kept as it is.
    #[serde(flatten)]
    other: toml::Table,
}

/// Shared model settings beside the calling app’s settings directory.
pub fn file(config_dir: &Path, production: bool) -> Option<PathBuf> {
    let name = if production {
        "assistant.toml"
    } else {
        "assistant-dev.toml"
    };
    Some(config_dir.parent()?.join("scramble").join(name))
}

/// What the models' keys are kept under in Credential Manager.
pub fn credential_service(production: bool) -> &'static str {
    if production {
        "scramble-assistant"
    } else {
        "scramble-assistant-dev"
    }
}

/// The models in `path`; none when it does not exist yet.
pub fn load(path: &Path) -> Result<Vec<Model>, String> {
    read(path).map(|shared| shared.models)
}

fn read(path: &Path) -> Result<Shared, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Shared::default()),
        Err(error) => Err(error.to_string()),
    }
}

/// Changes the models in `path` as `edit` says. They are read afresh
/// and the file locked meanwhile, so a change another app makes at the
/// same moment is not lost. Gives the models as saved, and what `edit`
/// gave.
pub fn change<T>(
    path: &Path,
    edit: impl FnOnce(&mut Vec<Model>) -> T,
) -> Result<(Vec<Model>, T), String> {
    let folder = path.parent().ok_or("The file has no folder.")?;
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    // Settings calls this on the window thread. Another application may
    // own the lock indefinitely. Return the error before reading or editing.
    let lock =
        std::fs::File::create(path.with_extension("lock")).map_err(|error| error.to_string())?;
    lock.try_lock().map_err(|error| error.to_string())?;
    let mut shared = read(path)?;
    let given = edit(&mut shared.models);
    let text = toml::to_string(&shared).map_err(|error| error.to_string())?;
    write(path, &format!("{HEADER}{text}")).map_err(|error| error.to_string())?;
    drop(lock);
    Ok((shared.models, given))
}

/// Writes `path` whole or not at all: to a file beside it first, then
/// put in its place.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let new = path.with_file_name(name);
    let mut file = std::fs::File::create(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&new, path)
}

/// `base`, or `base` with the first number from 2 that makes it an id
/// no model has.
pub fn unused_id(models: &[Model], base: &str) -> String {
    let taken = |id: &str| models.iter().any(|model| model.id == id);
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|number| format!("{base}-{number}"))
        .find(|id| !taken(id))
        .unwrap_or_default()
}

/// The models each time `path` changes, for `Subscription::run_with`;
/// an error where it cannot be read.
pub fn changes(path: PathBuf) -> impl iced::futures::Stream<Item = Result<Vec<Model>, String>> {
    let (sender, receiver) = iced::futures::channel::mpsc::channel(1);
    watch(path, sender);
    receiver
}

fn watch(
    path: PathBuf,
    mut sender: iced::futures::channel::mpsc::Sender<Result<Vec<Model>, String>>,
) -> std::thread::JoinHandle<()> {
    let mut last = stamp(&path);
    std::thread::Builder::new()
        .name("assistant models".into())
        .spawn(move || {
            while !sender.is_closed() {
                std::thread::sleep(POLL);
                let now = stamp(&path);
                if now == last {
                    continue;
                }
                match sender.try_send(load(&path)) {
                    Ok(()) => last = now,
                    Err(error) if error.is_disconnected() => return,
                    // Full: sent again next time.
                    Err(_) => {}
                }
            }
        })
        .expect("start the assistant models thread")
}

/// When the file last changed, and its size; `None` while there is none.
fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_file_watcher_stops_when_unsubscribed() {
        let dir = tempfile::tempdir().unwrap();
        let (sender, receiver) = iced::futures::channel::mpsc::channel(1);
        drop(receiver);
        let watcher = watch(dir.path().join("assistant.toml"), sender);
        let deadline = std::time::Instant::now() + POLL * 2;
        while !watcher.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(watcher.is_finished());
        watcher.join().unwrap();
    }

    fn model(id: &str, model: &str) -> Model {
        Model {
            id: id.to_owned(),
            provider: "ollama".to_owned(),
            model: model.to_owned(),
            address: None,
            context: None,
            name: None,
            vision: None,
            other: toml::Table::new(),
        }
    }

    #[test]
    fn no_file_is_no_models() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join("assistant.toml")).unwrap(), []);
    }

    #[test]
    fn a_busy_model_file_cannot_hold_the_window_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("assistant.toml");
        let owner = std::fs::File::create(path.with_extension("lock")).unwrap();
        owner.try_lock().unwrap();
        let (release, waiting) = std::sync::mpsc::channel();
        let guard = std::thread::spawn(move || {
            let _ = waiting.recv_timeout(std::time::Duration::from_secs(2));
            drop(owner);
        });
        let result = change(&path, |models| models.push(model("ollama-a", "a")));
        let _ = release.send(());
        guard.join().unwrap();
        assert!(result.is_err());
        assert!(!path.exists());
        change(&path, |models| models.push(model("ollama-b", "b"))).unwrap();
        assert_eq!(load(&path).unwrap(), [model("ollama-b", "b")]);
    }

    #[test]
    fn a_change_keeps_what_it_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scramble").join("assistant.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = "later = 1\n\n[[models]]\nid = \"ollama-a\"\nprovider = \"ollama\"\nmodel = \"a\"\ntemperature = 0.5\n";
        std::fs::write(&path, text).unwrap();
        let (models, ()) = change(&path, |models| models.push(model("ollama-b", "b"))).unwrap();
        assert_eq!(models.len(), 2);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with("# The assistant's models"));
        assert!(saved.contains("later = 1"));
        assert!(saved.contains("temperature = 0.5"));
        assert_eq!(load(&path).unwrap(), models);
    }

    #[test]
    fn changes_are_heard() {
        use iced::futures::StreamExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("assistant.toml");
        let mut heard = Box::pin(changes(path.clone()));
        change(&path, |models| models.push(model("ollama-a", "a"))).unwrap();
        let models = iced::futures::executor::block_on(heard.next()).unwrap();
        assert_eq!(models.unwrap()[0].id, "ollama-a");
    }
}
