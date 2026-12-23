//! Launch the chosen application alone. There is deliberately no document,
//! selection, text, clipboard or window argument in the launch function.
use super::*;

/// A program, or a shortcut to one.
pub fn application(path: &Path) -> bool {
    path.is_absolute() && prev::share::app_kind(path) != prev::share::AppKind::Missing
}

fn start(app: &Path) -> Result<(), String> {
    prev_windows::share::open_with(app, None).map_err(|error| error.to_string())
}

fn launch(id: DocId, app: PathBuf) -> Task<Message> {
    Task::perform(prev::bg::spawn(move || start(&app)), move |result| {
        let stopped = |_| Err("Could not launch the reading app.".to_owned());
        Message::ReadingAppOpened(id, result.unwrap_or_else(stopped))
    })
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
            prev::dialog::pick_apps(prev::fl!("reading-choose-app"), false),
            move |picked| Message::ReadingAppChosen(id, choose_only, picked.into_iter().next()),
        )
    }

    pub fn reading_app_chosen(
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
        self.save_checked_settings();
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

// Windows cannot say whether another program is ready to be typed into.
// Never synthesize a global Paste. Explicit Ask authorizes this clipboard
// transfer only, and the application path is the launcher's sole argument.
pub fn external_transfer(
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
        format!("Copied for {} — press Ctrl+V to paste", destination.name()),
    ))
}

impl Prev {
    pub fn deliver_ask(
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
