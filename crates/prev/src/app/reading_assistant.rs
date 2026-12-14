//! Launch the chosen application alone. There is deliberately no document,
//! selection, text, clipboard or window argument in the launch function.
use super::*;
use objc2_foundation::{NSBundle, NSString, NSURL};
use std::process::{Command, Stdio};

fn application(path: &Path) -> bool {
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        || !path.is_dir()
    {
        return false;
    }
    let Some(path) = path.to_str() else {
        return false;
    };
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
    let Some(bundle) = NSBundle::bundleWithURL(&url) else {
        return false;
    };
    bundle
        .objectForInfoDictionaryKey(&NSString::from_str("CFBundlePackageType"))
        .and_then(|v| v.downcast::<NSString>().ok())
        .is_some_and(|kind| kind.to_string() == "APPL")
        && bundle.executableURL().is_some()
}

// LaunchServices selects the app with -a. Passing no items activates an
// existing instance or starts it with an empty document list.
fn launch_command(app: &Path) -> Command {
    let mut cmd = Command::new("/usr/bin/open");
    cmd.arg("-a")
        .arg(app)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    cmd
}
fn launch(id: DocId, app: PathBuf) -> Task<Message> {
    Task::perform(
        async move {
            let result = launch_command(&app)
                .output()
                .map_err(|err| err.to_string())?;
            if result.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&result.stderr).trim().to_string())
            }
        },
        move |result| Message::ReadingAppOpened(id, result),
    )
}
impl Prev {
    pub(super) fn reading_assistant(&mut self, id: DocId, choose_only: bool) -> Task<Message> {
        if !choose_only
            && let Some(path) = self
                .settings
                .reading_assistant_app
                .as_ref()
                .filter(|p| application(p))
        {
            return launch(id, path.clone());
        }
        if self.reading_app_picker {
            return Task::none();
        }
        self.reading_app_picker = true;
        Task::perform(
            async move {
                rfd::AsyncFileDialog::new()
                    .set_title(&prev::fl!("reading-choose-app"))
                    .set_directory("/Applications")
                    .add_filter("Applications", &["app"])
                    .pick_file()
                    .await
                    .map(|file| file.path().to_owned())
            },
            move |picked| Message::ReadingAppChosen(id, choose_only, picked),
        )
    }
    pub(super) fn reading_app_chosen(
        &mut self,
        id: DocId,
        choose_only: bool,
        picked: Option<PathBuf>,
    ) -> Task<Message> {
        self.reading_app_picker = false;
        let Some(path) = picked else {
            return Task::none();
        };
        if self.tab(id).is_none() {
            return Task::none();
        }
        if !application(&path) {
            let error = prev::fl!("reading-invalid-app");
            if choose_only {
                self.settings_error = Some(error);
            } else if let Some(window) = self.tab_mut(id) {
                window.notice = Some(error);
            }
            return Task::none();
        }
        let previous = self.settings.reading_assistant_app.replace(path.clone());
        self.save_settings();
        if let Some(error) = self.settings_error.clone() {
            self.settings.reading_assistant_app = previous;
            if let Some(window) = self.tab_mut(id) {
                window.notice = Some(error);
            }
            return Task::none();
        }
        if choose_only || self.settings.uses_assistant_panel() {
            Task::none()
        } else {
            launch(id, path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_launcher_has_only_the_chosen_application_as_an_argument() {
        let app = Path::new("/Applications/An app with spaces.app");
        let cmd = launch_command(app);
        assert_eq!(cmd.get_program(), "/usr/bin/open");
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["-a", app.to_str().unwrap()]
        );
        assert_eq!(cmd.get_current_dir(), Some(Path::new("/")));
    }
    #[test]
    fn app_choice_rejects_a_document_or_an_empty_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("notes.app");
        std::fs::create_dir(&fake).unwrap();
        assert!(!application(&fake));
        assert!(!application(Path::new("/System/Applications")));
        assert!(application(Path::new("/System/Applications/TextEdit.app")));
    }
}

#[cfg(test)]
mod preference_tests {
    use super::*;
    #[test]
    fn changing_the_preference_only_remembers_the_application() {
        let scratch = tempfile::tempdir().unwrap();
        let prefs = scratch.path().join("prefs.toml");
        let mut app = Prev::with_settings(Settings::default(), Some(prefs.clone()), None, None);
        let id = window::Id::unique();
        let tab = app.new_tab(Content::Start(Default::default()));
        let doc = tab.id;
        app.windows
            .insert(id, Window::new(tab, Size::new(640., 900.)));
        let chosen = PathBuf::from("/System/Applications/TextEdit.app");
        let work = app.reading_app_chosen(doc, true, Some(chosen.clone()));
        assert!(
            iced_runtime::task::into_stream(work).is_none(),
            "Settings started a task"
        );
        assert_eq!(
            Settings::load_from(&prefs).unwrap().reading_assistant_app,
            Some(chosen.clone())
        );
        let work = app.reading_app_chosen(doc, false, None);
        assert!(iced_runtime::task::into_stream(work).is_none());
        assert_eq!(app.settings.reading_assistant_app, Some(chosen));
    }
}

// LaunchServices has no verified editable target for arbitrary applications.
// Never synthesize a global Paste. Explicit Ask authorizes this clipboard
// transfer only, and the application path is the launcher's sole argument.
fn external_transfer(
    destination: &prev::ask::Destination,
    draft: &prev::ask::Draft,
    validate: impl FnOnce(&Path) -> bool,
    copy: impl FnOnce(&prev::ask::Draft) -> Result<(), String>,
) -> Result<(PathBuf, String), String> {
    let prev::ask::Destination::App(Some(path)) = destination else {
        return Err("Choose an app in Settings → Assistant, then ask again.".into());
    };
    if !validate(path) {
        return Err(prev::fl!("reading-invalid-app"));
    }
    copy(draft)?;
    Ok((
        path.clone(),
        format!("Copied for {} — press ⌘V to paste", destination.name()),
    ))
}

impl Prev {
    pub(super) fn deliver_ask(
        &mut self,
        id: DocId,
        destination: prev::ask::Destination,
        result: Result<prev::ask::Draft, String>,
    ) -> Task<Message> {
        let Some((window, _)) = self.locate(id) else {
            return Task::none();
        };
        if self.active(window) != Some(id)
            || self.windows[&window].settings_open
            || destination != prev::ask::Destination::from_settings(&self.settings)
        {
            return Task::none();
        }
        let delivery = match result {
            Ok(draft) if destination == prev::ask::Destination::Panel => {
                return self.compose_ask(id, draft);
            }
            Ok(draft) => {
                external_transfer(&destination, &draft, application, prev::paste::copy_ask)
            }
            Err(error) => Err(error),
        };
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        match delivery {
            Ok((path, notice)) => {
                tab.notice = Some(notice);
                launch(id, path)
            }
            Err(error) => {
                tab.notice = Some(error);
                Task::none()
            }
        }
    }
}

#[test]
fn ask_external_copy_is_explicit_and_never_launches_with_content() {
    let destination = prev::ask::Destination::App(Some("/Applications/Test.app".into()));
    let draft = prev::ask::Draft::text("心 \nΔ 🧪".into());
    let mut copied = Vec::new();
    let (path, notice) = external_transfer(
        &destination,
        &draft,
        |_| true,
        |data| {
            copied.push(data.text.clone());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(copied.as_slice(), std::slice::from_ref(&draft.text));
    assert_eq!(notice, "Copied for Test — press ⌘V to paste");
    assert_eq!(launch_command(&path).get_args().count(), 2);
    assert!(external_transfer(&destination, &draft, |_| false, |_| panic!("invalid app")).is_err());
}
