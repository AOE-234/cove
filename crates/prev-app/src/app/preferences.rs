use super::{column, *};
use prev_store::{bookmarks::BookmarkStore, note_folders::NoteFolderStore};

use std::{
    io,
    sync::Arc,
    thread::{JoinHandle, ThreadId},
};

/// One write in flight and one replaceable snapshot per file. A completion
/// for a job drained on close can never retire its successor.
pub(super) struct Latest<T: Send + Sync + 'static> {
    saved: Arc<T>,
    next: Option<(PathBuf, Arc<T>)>,
    running: Option<JoinHandle<io::Result<Arc<T>>>>,
    write: fn(&Path, &T, &T) -> io::Result<()>,
    /// The last write was refused, so `saved` is behind what was chosen.
    pub(super) failed: bool,
}

impl<T: Send + Sync + 'static> Drop for Latest<T> {
    fn drop(&mut self) {
        // If the runtime tears down without another update, the final
        // snapshot must still follow the older write before we let go.
        if let Err(error) = self.drain() {
            eprintln!("Could not finish saving preferences: {error}");
        }
    }
}

impl<T: Send + Sync + 'static> Latest<T> {
    pub(super) fn new(saved: Arc<T>, write: fn(&Path, &T, &T) -> io::Result<()>) -> Self {
        Self {
            saved,
            write,
            next: None,
            running: None,
            failed: false,
        }
    }
    pub(super) fn queue(&mut self, path: PathBuf, next: Arc<T>) {
        self.next = Some((path, next));
    }
    fn start(&mut self) -> io::Result<Task<Message>> {
        if self.running.is_some() {
            return Ok(Task::none());
        }
        let Some((path, next)) = self.next.clone() else {
            return Ok(Task::none());
        };
        let previous = self.saved.clone();
        let write = self.write;
        let (done, ready) = iced::futures::channel::oneshot::channel();
        let job = std::thread::Builder::new()
            .name("cove-preferences".into())
            .spawn(move || {
                let result = write(&path, &previous, &next);
                let _ = done.send(());
                result.map(|()| next)
            })?;
        self.next = None;
        let id = job.thread().id();
        self.running = Some(job);
        Ok(Task::perform(ready, move |_| {
            Message::PreferencesWritten(id)
        }))
    }
    fn finish(&mut self, id: Option<ThreadId>) -> io::Result<()> {
        if let Some(job) = self
            .running
            .take_if(|j| id.is_none_or(|id| j.thread().id() == id))
        {
            self.failed = true;
            self.saved = job
                .join()
                .map_err(|_| io::Error::other("preferences writer stopped"))??;
            self.failed = false;
        }
        Ok(())
    }
    pub(super) fn drain(&mut self) -> io::Result<()> {
        self.drain_or_retry(None)
    }
    /// As [`Self::drain`]; when nothing waits and the last write was refused,
    /// `current` gets one more try.
    fn drain_or_retry(&mut self, current: Option<(PathBuf, Arc<T>)>) -> io::Result<()> {
        let earlier = self.finish(None);
        if self.failed && self.next.is_none() {
            self.next = current;
        }
        let Some((path, next)) = self.next.take() else {
            return earlier;
        };
        // The waiting snapshot also holds whatever an earlier write failed
        // to save, so only its own outcome counts.
        self.failed = true;
        (self.write)(&path, &self.saved, &next)?;
        self.failed = false;
        self.saved = next;
        Ok(())
    }
}

impl Prev {
    /// Window transitions are opt-in. The selected Laser follows the
    /// system's motion setting independently, like its fading tail.
    pub fn apply_motion(&self) {
        ui::motion::set_reduced(self.motion_off());
        pdf_window::laser::set_system_motion(self.system_animations);
    }

    pub fn reset_storage_drafts(&mut self) {
        for storage in Storage::ALL {
            self.storage_drafts[storage.index()] = shown_path(storage.path(&self.settings));
            self.storage_errors[storage.index()] = None;
        }
    }

    /// Keeps `storage` at `path` from now on, in the settings file too,
    /// once the place checks out; otherwise says why under its row.
    pub(super) fn set_storage(&mut self, storage: Storage, path: PathBuf) {
        let path = prev_store::paths::expand_home(&path);
        let path = match storage {
            // A folder given for the bookmarks file gets the file inside it.
            Storage::Bookmarks if path.is_dir() => path.join("bookmarks.toml"),
            _ => path,
        };
        if let Err(problem) = check_storage(storage, &path) {
            self.storage_errors[storage.index()] = Some(problem);
            return;
        }
        let folders = self.settings.locations().note_folders;
        if storage == Storage::Bookmarks
            && let new = path.with_file_name("note-folders.toml")
            && let Err(error) = NoteFolderStore::follow(&folders, &new)
        {
            self.storage_errors[storage.index()] = Some(prev::fl!(
                "settings-note-folders-move-failed",
                path = shown_path(&new),
                error = error.to_string()
            ));
            return;
        }
        // Last, so that a move refused above leaves no early copy, which
        // would count at the next try.
        if storage == Storage::Bookmarks
            && let Err(error) = BookmarkStore::follow(&self.settings.locations().bookmarks, &path)
        {
            self.storage_errors[storage.index()] = Some(prev::fl!(
                "settings-bookmarks-move-failed",
                path = shown_path(&path),
                error = error.to_string()
            ));
            return;
        }
        match storage {
            Storage::Signatures => self.settings.signatures = path,
            Storage::Versions => self.settings.versions = path,
            Storage::Bookmarks => self.settings.bookmarks = path,
        }
        prev_store::paths::set_locations(self.settings.locations());
        // Before anything is written there: what is open shows the old place.
        self.for_each_pdf_mut(|_, pdf| match storage {
            Storage::Signatures => pdf.forget_signatures(),
            Storage::Versions => {}
            Storage::Bookmarks => pdf.reload_lists(),
        });
        self.save_settings();
        self.storage_errors[storage.index()] = None;
        self.storage_editing = None;
        self.reset_storage_drafts();
    }

    /// The folder Settings ▸ Storage's Show in Finder shows: the one holding
    /// the settings file, reading places and recents.
    pub fn storage_folder(&self) -> Option<PathBuf> {
        self.settings_path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(prev_store::paths::data_dir)
    }

    /// Where prev keeps its files. Each path can be typed, then applied
    /// with Enter or Apply, or chosen with the folder dialog.
    pub(super) fn storage_view(&self) -> Element<'_, Message> {
        let mut rows = column![].spacing(12);
        for storage in Storage::ALL {
            let draft = &self.storage_drafts[storage.index()];
            let changed = *draft != shown_path(storage.path(&self.settings));
            // A path being typed, changed or refused stays a text field; any
            // other shows the whole path when it fits, else shortened in the
            // middle ("~/Library/…/prev-dev/signatures"), never cut mid-letter
            // at its end, with the full path on hover. A click types into it.
            let typing = changed
                || self.storage_editing == Some(storage)
                || self.storage_errors[storage.index()].is_some();
            let field: Element<'_, Message> = if typing {
                component::text_field(
                    storage.label(),
                    draft,
                    Backdrop::ContainerHigh,
                    move |input| {
                        input
                            .id(settings_view::storage_input_id(storage))
                            .on_input(move |text| Message::StorageDraft(storage, text))
                            .on_submit(Message::StorageApply(storage))
                    },
                )
            } else {
                settings_view::shown_storage_path(storage.label(), draft.clone(), storage)
            };
            let mut entry = prev::line![container(field).width(Fill),]
                .spacing(8)
                .align_y(Center);
            if changed {
                entry = entry.push(component::beside_field(
                    ui::button(ButtonKind::Filled, prev::fl!("settings-storage-apply"))
                        .on_press(Message::StorageApply(storage)),
                ));
            }
            let choose = ui::button(ButtonKind::Tonal, prev::fl!("settings-storage-choose"))
                .on_press(Message::StorageChoose(storage));
            entry = entry.push(if typing {
                component::beside_field(choose)
            } else {
                choose.into()
            });
            rows = rows.push(entry);
            if let Some(problem) = &self.storage_errors[storage.index()] {
                rows = rows.push(ui::aligned(
                    ui::styled(problem.as_str(), Type::BodySmall).style(style::error_text),
                ));
            }
        }
        let note = match self.settings_path.as_deref().map(shown_path) {
            Some(file) if !file.is_empty() => prev::fl!("settings-storage-note", file = file),
            _ => prev::fl!("settings-storage-note-no-path"),
        };
        rows.push(ui::styled(note, Type::BodySmall).style(style::on_surface_variant))
            .push(
                ui::button(
                    ButtonKind::Tonal,
                    prev::fl!("settings-storage-show-in-finder"),
                )
                .on_press(Message::ShowStorageInFinder),
            )
            .into()
    }

    /// Each interface language appears in its own language.
    pub(super) fn language_field(&self) -> Element<'_, Message> {
        let system = LanguageChoice {
            tag: SYSTEM_LANGUAGE.to_owned(),
            label: prev::fl!(
                "settings-language-system",
                language = prev::i18n::system_language_name()
            ),
        };
        let mut choices = vec![system];
        choices.extend(
            prev::i18n::languages()
                .iter()
                .map(|(tag, name)| LanguageChoice {
                    tag: tag.clone(),
                    label: name.clone(),
                }),
        );
        // A language prev no longer has shows as following the system.
        let selected = choices
            .iter()
            .find(|choice| choice.tag == self.settings.language)
            .unwrap_or(&choices[0])
            .clone();
        settings_view::edged_popup(
            ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
                Message::LanguageSelected(choice.tag)
            })
            .width(Fill)
            .top_room(settings_view::MENU_ROOM),
        )
    }

    /// Text input follows the keyboard or a chosen language.
    pub(super) fn input_language_field(&self) -> Element<'_, Message> {
        let mut choices = vec![LanguageChoice {
            tag: SYSTEM_LANGUAGE.to_owned(),
            label: prev::fl!("settings-input-language-system"),
        }];
        choices.extend(INPUT_LANGUAGES.iter().map(|(tag, name)| LanguageChoice {
            tag: (*tag).to_owned(),
            label: (*name).to_owned(),
        }));
        let selected = choices
            .iter()
            .find(|choice| choice.tag == self.settings.input_language)
            .unwrap_or(&choices[0])
            .clone();
        settings_view::edged_popup(
            ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
                Message::InputLanguageSelected(choice.tag)
            })
            .width(Fill)
            .top_room(settings_view::MENU_ROOM),
        )
    }

    /// Sets the side empty text fields start on: the chosen input
    /// language's, else the keyboard layout's, else the interface's.
    pub(super) fn apply_input_direction(&self) {
        let right_to_left = match self.settings.chosen_input_language() {
            Some(tag) => prev::i18n::is_right_to_left(tag),
            None => self.keyboard_rtl.unwrap_or_else(prev::i18n::right_to_left),
        };
        ui::dir::set_input_right_to_left(right_to_left);
    }

    /// The button that makes prev the system's default app, and how the
    /// last try went.
    pub(super) fn default_app_view(&self) -> Element<'_, Message> {
        let (note, button) = (
            prev::fl!("settings-default-app-note-macos"),
            prev::fl!("settings-default-app-button"),
        );
        let summary = self.default_app_status.map(|status| {
            prev::fl!(
                "settings-default-app-status",
                set = status.set,
                total = status.total
            )
        });
        let mut action = row![].spacing(12).align_y(Center);
        if let (Some(status), Some(summary)) = (self.default_app_status, &summary) {
            action = action.push(component::tip(status_dot(status), summary.clone()));
        }
        action =
            action.push(ui::button(ButtonKind::Tonal, button).on_press(Message::MakeDefaultApp));
        let mut rows = column![
            row![
                column![
                    ui::styled(prev::fl!("settings-default-app-label"), Type::BodyLarge),
                    ui::aligned(
                        ui::styled(note, Type::BodyMedium).style(style::on_surface_variant)
                    ),
                ]
                .spacing(2)
                .width(Fill),
                action,
            ]
            .spacing(16)
            .align_y(Center)
        ]
        .spacing(8);
        let problem = match &self.default_app {
            Some(Err(default_app::Failure::NoBundle)) => {
                Some(prev::fl!("settings-default-app-no-bundle"))
            }
            Some(Err(default_app::Failure::Other(error))) => Some(prev::fl!(
                "settings-default-app-failed",
                error = error.as_str()
            )),
            _ => None,
        };
        if let Some(problem) = problem {
            rows = rows.push(ui::aligned(
                ui::styled(problem, Type::BodySmall).style(style::error_text),
            ));
        } else if let Some(summary) = summary {
            rows = rows.push(ui::aligned(
                ui::styled(summary, Type::BodySmall).style(style::on_surface_variant),
            ));
        }
        rows.into()
    }

    /// The switches that make prev ask before an agent's tool of each
    /// kind runs.
    pub(super) fn ask_before_view(&self) -> Element<'_, Message> {
        // With outside control off, nothing asks: the switches show dimmed
        // and cannot be changed, and keep their stored values for when it
        // is turned on again.
        let enabled = self.settings.outside_control;
        let mut rows = column![ui::aligned(
            ui::styled(prev::fl!("settings-ask-before-note"), Type::BodyMedium)
                .style(style::on_surface_variant)
        )]
        .spacing(4);
        for kind in tools::Kind::ALL {
            let label = match kind {
                tools::Kind::Read => prev::fl!("settings-ask-reading"),
                tools::Kind::View => prev::fl!("settings-ask-viewing"),
                tools::Kind::Markup => prev::fl!("settings-ask-marking-up"),
            };
            rows = rows.push(
                row![
                    container(ui::styled(label, Type::BodyLarge).style(move |theme| {
                        iced::widget::text::Style {
                            color: (!enabled).then(|| ui::Scheme::of(theme).disabled),
                        }
                    }))
                    .width(Fill),
                    crate::ui::toggle(kind.asks(&self.settings.ask_before))
                        .on_toggle_maybe(
                            enabled.then_some(move |asks| Message::AskBeforeToggled(kind, asks)),
                        )
                        .size(28),
                ]
                .spacing(16)
                .align_y(Center),
            );
        }
        rows.into()
    }

    /// The agents allowed to control prev, which Forget asks about again.
    pub(super) fn allowed_agents_view(&self) -> Element<'_, Message> {
        if self.settings.allowed_agents.is_empty() {
            return space().into();
        }
        row![
            container(ui::aligned(
                ui::styled(
                    prev::fl!(
                        "settings-allowed-agents",
                        agents = self.settings.allowed_agents.join(", ")
                    ),
                    Type::BodyMedium
                )
                .style(style::on_surface_variant)
            ))
            .width(Fill),
            ui::button(ButtonKind::Text, prev::fl!("settings-forget-agents"))
                .on_press(Message::ForgetAgents),
        ]
        .spacing(16)
        .align_y(Center)
        .into()
    }
}

/// Reads again how many file types prev opens.
pub(super) fn refresh_default_app_status() -> Task<Message> {
    Task::perform(default_app::status(), Message::DefaultAppStatus)
}

/// A dot for how many file types prev opens: red for none, amber for
/// some, green for all. The same in every theme, as traffic lights are.
fn status_dot(status: default_app::Status) -> Element<'static, Message> {
    let color = if status.set == 0 {
        Color::from_rgb8(0xd9, 0x30, 0x25)
    } else if status.set < status.total {
        Color::from_rgb8(0xf2, 0xa9, 0x00)
    } else {
        Color::from_rgb8(0x1e, 0x8e, 0x3e)
    };
    container(iced::widget::space().width(12).height(12))
        .style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: iced::border::rounded(6),
            ..container::Style::default()
        })
        .into()
}

/// Languages for the input language setting, named in themselves. The
/// setting only sets the side an empty field starts on, so any language
/// can be offered, not only those prev has text for.
const INPUT_LANGUAGES: &[(&str, &str)] = &[
    ("ar", "العربية"),
    ("bn", "বাংলা"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("ms", "Bahasa Melayu"),
    ("nb", "Norsk bokmål"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("ps", "پښتو"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sv", "Svenska"),
    ("sw", "Kiswahili"),
    ("ta", "தமிழ்"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("vi", "Tiếng Việt"),
    ("yi", "ייִדיש"),
    ("zh", "中文"),
];

/// An entry of the Settings language list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LanguageChoice {
    tag: String,
    label: String,
}

impl std::fmt::Display for LanguageChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

impl Prev {
    pub(super) fn color_prefs(&self) -> pdf_window::ColorPrefs {
        pdf_window::ColorPrefs {
            recent_colors: self.settings.recent_colors.clone(),
            custom_swatches: self.settings.custom_swatches.clone(),
            palette_overrides: self.settings.palette_overrides.clone(),
        }
    }

    pub(super) fn broadcast_color_prefs(&mut self) {
        let prefs = self.color_prefs();
        self.for_each_doc_mut(|document| document.set_color_prefs(prefs.clone()));
    }

    pub(super) fn save_and_broadcast_markup_tools(
        &mut self,
        tools: settings::MarkupTools,
    ) -> Task<Message> {
        let before = self.settings.markup_tools.unwrap_or_default();
        if before == tools {
            return Task::none();
        }
        self.settings.markup_tools = Some(tools);
        self.save_settings_if_writable();
        self.for_each_doc_mut(|document| document.set_markup_tools(tools));
        Task::none()
    }

    pub(super) fn save_reading_control(&mut self, control: ReadingControl) {
        match control {
            ReadingControl::Speed(speed) => self.settings.scroll_speed = speed,
            ReadingControl::Link(mode) if mode != self.settings.linked_scroll_mode => {
                self.settings.linked_scroll_mode = mode;
            }
            _ => return,
        }
        self.save_settings_if_writable();
        self.for_each_doc_mut(|document| document.apply_reading_control(control));
    }

    pub(super) fn save_and_broadcast_laser_prefs(
        &mut self,
        color: [u8; 3],
        tail: bool,
        gravity: bool,
        duration: settings::LaserTrailDuration,
        size: settings::LaserSize,
    ) {
        self.settings.laser_color = color;
        self.settings.laser_tail = tail;
        self.settings.laser_gravity = gravity;
        self.settings.laser_trail_duration = duration;
        self.settings.laser_size = size;
        self.save_settings_if_writable();
        self.for_each_doc_mut(|document| {
            document.set_laser_prefs(color, tail, gravity, duration, size);
        });
    }

    pub(super) fn save_and_broadcast_split_orientation(
        &mut self,
        orientation: settings::SplitOrientation,
    ) {
        self.settings.split_orientation = orientation;
        self.save_settings_if_writable();
        self.for_each_doc_mut(|document| document.set_split_orientation_pref(orientation));
    }

    pub(super) fn save_settings(&mut self) {
        if let Some(path) = self.settings_path.clone() {
            self.settings_error = None;
            self.settings_unreadable = false;
            self.settings_write
                .queue(path, Arc::new(self.settings.clone()));
        } else {
            self.settings_error = Some(prev::fl!("settings-no-location"));
        }
    }

    /// These callers roll back the choice on failure before installing a
    /// menu, configuring shortcuts or launching another application.
    pub(super) fn save_checked_settings(&mut self) {
        self.save_settings();
        self.drain_settings();
    }

    fn drain_settings(&mut self) {
        if let Err(error) = self.settings_write.drain() {
            self.settings_failed(error);
        }
    }

    fn settings_failed(&mut self, error: io::Error) {
        self.settings_error = Some(prev::fl!("settings-save-failed", error = error.to_string()));
    }

    pub(super) fn write_preferences(&mut self) -> Task<Message> {
        let settings = self.settings_write.start().unwrap_or_else(|error| {
            self.settings_failed(error);
            Task::none()
        });
        let folder = self.folder_write.start().unwrap_or_else(|error| {
            self.folder_failed(error);
            Task::none()
        });
        Task::batch([settings, folder])
    }

    pub(super) fn preferences_written(&mut self, id: ThreadId) -> Task<Message> {
        if let Err(error) = self.settings_write.finish(Some(id)) {
            self.settings_failed(error);
        }
        if let Err(error) = self.folder_write.finish(Some(id)) {
            self.folder_failed(error);
        }
        Task::none()
    }

    /// Quit and explicit rereads observe the last accepted choices.
    pub fn drain_preferences(&mut self) {
        self.submit_places();
        let _ = self.places.drain();
        prev::recents_macos::drain();
        let refused = self.settings_write.failed;
        let settings = Arc::new(self.settings.clone());
        let settings = self.settings_path.clone().zip(Some(settings));
        match self.settings_write.drain_or_retry(settings) {
            Ok(()) if refused => self.settings_error = None,
            Ok(()) => {}
            Err(error) => self.settings_failed(error),
        }
        let folder = prev_store::paths::folder_choices_file().zip(self.grading.clone());
        if let Err(error) = self.folder_write.drain_or_retry(folder) {
            self.folder_failed(error);
        }
    }
}

#[test]
fn drain_writes_the_latest_preferences_on_the_calling_thread() {
    let here = std::thread::current().id();
    let mut latest = Latest::new(Arc::new((here, 0)), |_, saved, next| {
        if *saved != (std::thread::current().id(), 0) || next.1 != 2 {
            return Err(io::Error::other("unexpected thread or snapshot"));
        }
        Ok(())
    });
    latest.queue("prefs".into(), Arc::new((here, 1)));
    latest.queue("prefs".into(), Arc::new((here, 2)));
    latest.drain().unwrap();
    assert_eq!(latest.saved.1, 2);
}

#[test]
fn a_refused_choice_is_tried_once_more_at_the_end_and_never_on_its_own() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static TRIES: AtomicUsize = AtomicUsize::new(0);
    let mut latest = Latest::new(Arc::new(0), |_, saved, next| {
        assert_eq!(*saved, 0);
        match (TRIES.fetch_add(1, Ordering::Relaxed), *next) {
            (0, 1) | (1, 2) => Err(io::Error::other("refused")),
            (2, 2) => Ok(()),
            other => panic!("{other:?}"),
        }
    });
    let current = || Some(("prefs".into(), Arc::new(2)));
    latest.queue("prefs".into(), Arc::new(1));
    assert!(latest.drain().is_err() && latest.failed);
    latest.drain().unwrap();
    assert_eq!(TRIES.load(Ordering::Relaxed), 1);
    assert!(latest.drain_or_retry(current()).is_err() && latest.failed);
    latest.drain_or_retry(current()).unwrap();
    assert!(!latest.failed && *latest.saved == 2);
    latest.drain_or_retry(current()).unwrap();
    assert_eq!(TRIES.load(Ordering::Relaxed), 3);
}
