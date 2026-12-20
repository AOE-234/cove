//! Public builds only. Workers may prepare an offer. Only accepted Quit can hand it off.
use super::*;
use prev_store::{atomic, paths, session::restart};
use std::io::{self, BufRead};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const VERSION: &str = env!("COVE_VERSION");
const BUILD: &str = env!("COVE_BUILD");
const HELPER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cove-update"));
const KEYS: &str = match option_env!("COVE_UPDATE_KEYS") {
    Some(keys) => keys,
    None => "",
};

#[derive(Debug, Clone)]
pub enum Event {
    Enable(bool),
    Act,
    /// The ↻ on Start: `Act` without opening Settings. When an update is
    /// ready it asks first.
    Button,
    /// The answer to the ↻'s question: Restart, or Later (or Escape).
    Answered(bool),
    Timer(u64),
    Progress(u64, String),
    Finished(u64, State),
}

#[derive(Debug, Clone, Default)]
pub enum State {
    #[default]
    Idle,
    Current,
    Checking,
    Downloading(String),
    Ready(String, Arc<Stage>),
    Download,
    Failed,
    Offline,
}

#[derive(Debug)]
pub struct Stage {
    pub dir: PathBuf,
    ticket: String,
    owner: Mutex<Option<tempfile::TempDir>>,
}

impl Stage {
    fn new(root: &Path) -> io::Result<Self> {
        restart::prepare(root)?;
        let owner = tempfile::Builder::new().prefix("stage-").tempdir_in(root)?;
        Ok(Self {
            dir: owner.path().to_owned(),
            ticket: String::new(),
            owner: Mutex::new(Some(owner)),
        })
    }

    fn command(&self, mode: &str) -> io::Result<Command> {
        let mut command = Command::new(self.dir.join("update"));
        command
            .arg(mode)
            .arg(bundle()?)
            .arg(&self.dir)
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(command)
    }

    fn check(root: PathBuf, generation: u64) -> io::Result<State> {
        let mut stage = Self::new(&root)?;
        restart::helper(&stage.dir.join("update"), HELPER)?;
        let mut child = stage
            .command("check")?
            .args([VERSION, BUILD, KEYS])
            .stdout(Stdio::piped())
            .spawn()?;
        let mut result = State::Failed;
        for line in io::BufReader::new(child.stdout.take().unwrap()).lines() {
            let line = line?;
            match line.split_whitespace().collect::<Vec<_>>().as_slice() {
                ["downloading", v] => crate::post(External::Updates(Event::Progress(
                    generation,
                    v.to_string(),
                ))),
                ["current"] => result = State::Current,
                ["download"] => result = State::Download,
                ["offline"] => result = State::Offline,
                ["ready", v, ticket] => {
                    stage.ticket = ticket.to_string();
                    result = State::Ready(v.to_string(), Arc::new(stage));
                    break;
                }
                _ => result = State::Failed,
            }
        }
        Ok(if child.wait()?.success() {
            result
        } else {
            State::Failed
        })
    }

    fn handoff(&self, restart: bool) -> io::Result<()> {
        if paths::read_regular(&self.dir.join("update"), HELPER.len() as u64)? != HELPER {
            return Err(io::Error::other("Changed update helper"));
        }
        self.command("install")?
            .args([
                self.ticket.as_str(),
                if restart { "restart" } else { "quit" },
                "-",
            ])
            .spawn()?;
        if let Some(dir) = self.owner.lock().unwrap().take() {
            let _ = dir.keep();
        }
        Ok(())
    }
}

fn bundle() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let app = exe
        .ancestors()
        .nth(3)
        .ok_or_else(|| io::Error::other("Missing bundle"))?;
    if !exe.ends_with("Contents/MacOS/prev") || !app.extension().is_some_and(|ext| ext == "app") {
        return Err(io::Error::other("Outside app bundle"));
    }
    Ok(app.to_owned())
}

/// How the ↻ on Start looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Idle,
    Busy,
    Ready,
    Failed,
}

thread_local! {
    /// The ↻ on Start and its tooltip; `None` while checks are off.
    pub static START_BUTTON: std::cell::RefCell<Option<(Look, String)>> = const { std::cell::RefCell::new(None) };
}

#[derive(Default)]
pub struct Updates {
    pub enabled: bool,
    pub state: State,
    pub restart: bool,
    generation: u64,
    root: PathBuf,
    silent: bool,
    pub restore: Option<PathBuf>,
    clean: Option<PathBuf>,
    pub problem: Option<&'static str>,
    pub opening: bool,
    pub extra: Vec<PathBuf>,
    /// The ↻'s restart question is up.
    pub asking: bool,
    #[cfg(headless)]
    pub handoffs: Vec<bool>,
    /// The ↻'s questions, as title and detail, in place of the sheet.
    #[cfg(headless)]
    pub questions: Vec<(String, String)>,
}

/// What the ↻ asks before restarting to install Cove `version`.
pub fn restart_question(version: &str) -> prev::trash_macos::Question {
    prev::trash_macos::Question {
        title: format!("Restart to update to Cove {version}?"),
        detail: "Cove saves your work, restarts and reopens your files.".into(),
        confirm: "Restart".into(),
        cancel: "Later".into(),
        dont_ask: None,
        risky: false,
    }
}

#[derive(serde::Deserialize)]
struct Launch {
    nonce: String,
    version: String,
    build: String,
    path: PathBuf,
    folder: String,
    restart: bool,
    fallback: Release,
}

#[derive(serde::Deserialize)]
struct Release {
    version: String,
    build: String,
}

fn timer(generation: u64, seconds: u64) -> Task<Message> {
    Task::perform(prev::bg::delay(Duration::from_secs(seconds)), move |_| {
        Message::Updates(Event::Timer(generation))
    })
}

impl Updates {
    pub(super) fn start(&mut self) -> Task<Message> {
        let Some(root) = paths::state_dir().map(|p| p.join("Updates")) else {
            return Task::none();
        };
        self.load(root);
        if let Ok(app) = bundle() {
            self.confirm(&app);
        }
        timer(self.generation, 120)
    }

    fn load(&mut self, root: PathBuf) {
        self.root = root;
        self.enabled = match paths::read_regular(&self.root.join("automatic"), 3) {
            Ok(value) => value == b"on",
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        };
    }

    fn confirm(&mut self, app: &Path) {
        let Ok(bytes) = paths::read_regular(&self.root.join("launch.json"), 8192) else {
            return;
        };
        let Ok(l) = serde_json::from_slice::<Launch>(&bytes) else {
            return;
        };
        if l.path != app
            || !l.folder.starts_with("stage-")
            || l.folder.contains('/')
            || l.nonce.len() != 36
            || l.nonce.contains('/')
        {
            return;
        }
        let folder = self.root.join(l.folder);
        if l.version == VERSION && l.build == BUILD {
            let proof = serde_json::json!({"nonce":l.nonce,"version":VERSION,"build":BUILD,"pid":std::process::id()});
            let _ = atomic::write_create_new(
                &folder.join(format!("launch-ok-{}", l.nonce)),
                proof.to_string().as_bytes(),
            );
            self.clean = Some(folder.join(format!("clean-{}", l.nonce)));
        } else if l.fallback.version != VERSION || l.fallback.build != BUILD {
            return;
        }
        // An interruption between journal and exchange leaves the other
        // version installed. It may restore, but never confirm its peer.
        let file = folder.join("relaunch.toml");
        if l.restart && file.is_file() {
            self.restore = Some(file);
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Checking | State::Downloading(_))
    }

    pub fn button(&self) -> &'static str {
        match self.state {
            State::Ready(..) => "Restart to Update",
            State::Download => "Download…",
            State::Failed => "Retry",
            _ => "Check Now",
        }
    }

    pub fn status(&self) -> String {
        if let Some(note) = self.problem {
            return note.into();
        }
        if !self.enabled {
            return "Update checks are off.".into();
        }
        match &self.state {
            State::Idle => format!("Cove {VERSION} · Checks GitHub Releases daily."),
            State::Current => format!("Cove {VERSION} is up to date."),
            State::Checking => "Checking for Updates…".into(),
            State::Downloading(v) => format!("Downloading Cove {v}…"),
            State::Ready(v, _) => {
                format!("Cove {v} is ready. Restart now or install when you quit.")
            }
            State::Download => "Download the latest version from GitHub Releases.".into(),
            State::Offline => "Couldn’t reach GitHub. Cove will try again later.".into(),
            State::Failed => "Update Failed · Cove couldn’t verify the update.".into(),
        }
    }

    pub fn menu(&self) -> (String, Option<ui::reading::more::UpdateRow>) {
        match &self.state {
            State::Ready(v, _) => (
                format!("Restart to Update to Cove {v}…"),
                Some((
                    "Restart to Update",
                    v.clone(),
                    "Save open changes, restart Cove, and reopen your windows.",
                )),
            ),
            State::Failed if self.silent => ("Check for Updates…".into(), None),
            State::Failed => (
                "Retry Update Check".into(),
                Some((
                    "Update Failed",
                    "Retry".into(),
                    "Couldn't check for updates right now. Select to try again.",
                )),
            ),
            State::Download => ("Download Update…".into(), None),
            State::Checking | State::Downloading(_) => (self.status(), None),
            _ => ("Check for Updates…".into(), None),
        }
    }

    pub fn start_button(&self) -> Option<(Look, String)> {
        if !self.enabled {
            return None;
        }
        Some(match &self.state {
            State::Ready(v, _) => (Look::Ready, format!("Cove {v} is ready. Restart to Update")),
            State::Failed | State::Offline if !self.silent => {
                (Look::Failed, "Couldn't check. Click to try again".into())
            }
            State::Checking | State::Downloading(_) => (Look::Busy, self.status()),
            _ => (Look::Idle, self.menu().0.trim_end_matches('…').into()),
        })
    }

    pub fn restart_path(&self) -> Option<PathBuf> {
        if self.restart
            && let State::Ready(_, stage) = &self.state
        {
            Some(stage.dir.join("relaunch.toml"))
        } else {
            None
        }
    }

    pub(super) fn accepted(&mut self) -> io::Result<()> {
        if self.enabled
            && let State::Ready(_, stage) = &self.state
        {
            #[cfg(headless)]
            if stage.ticket.is_empty() {
                self.handoffs.push(self.restart);
                return Ok(());
            }
            stage.handoff(self.restart)?;
        }
        if let Some(path) = &self.clean {
            let _ = atomic::write_create_new(path, b"");
        }
        Ok(())
    }

    #[cfg(headless)]
    pub fn fixture(&mut self, root: &Path) {
        let root = &root.join("Updates");
        self.load(root.to_owned());
        if self.enabled {
            self.state = State::Ready("0.14.24".into(), Arc::new(Stage::new(root).unwrap()));
        }
    }
}

impl Prev {
    pub(super) fn sync_updates(&mut self, dialog_open: bool) {
        let u = &mut self.updates;
        if u.opening && self.session.opening.is_empty() && !self.session.checking() {
            u.opening = false;
            if let Some(file) = u.restore.take() {
                let _ = restart::restored(&file);
            }
        }
        let (title, row) = u.menu();
        ui::reading::more::UPDATE_ROW.set(row);
        START_BUTTON.set(u.start_button());
        prev::menu_macos::update_item(&title, u.enabled && !u.busy() && !dialog_open && !u.asking);
    }

    fn restart_to_update(&mut self) -> Task<Message> {
        self.updates.problem = None;
        self.updates.restart = true;
        self.begin_quit()
    }

    /// Shows the ↻'s question as a sheet on the focused window. No window
    /// to show it on counts as Later.
    fn ask_restart(&mut self, question: prev::trash_macos::Question) -> Task<Message> {
        self.updates.asking = true;
        #[cfg(headless)]
        {
            self.updates
                .questions
                .push((question.title, question.detail));
            Task::none()
        }
        #[cfg(not(headless))]
        {
            let Some(window) = self.focused.or_else(|| self.windows.keys().next().copied()) else {
                self.updates.asking = false;
                return Task::none();
            };
            with_live_title_bar(window, move |handle| {
                let answer = |restart, _| crate::post(External::Updates(Event::Answered(restart)));
                if prev::trash_macos::ask(handle, &question, answer) {
                    Message::Nothing
                } else {
                    Message::Updates(Event::Answered(false))
                }
            })
        }
    }

    pub(super) fn update_cove(&mut self, event: Event) -> Task<Message> {
        let u = &mut self.updates;
        match event {
            Event::Enable(on) => {
                u.generation += 1;
                u.state = State::Idle;
                u.restart = false;
                u.problem = None;
                u.enabled = on;
                if restart::prepare(&u.root)
                    .and_then(|()| {
                        atomic::write_checked(
                            &u.root.join("automatic"),
                            if on { b"on" } else { b"off" },
                        )
                    })
                    .is_err()
                {
                    u.enabled = false;
                    u.problem = Some(
                        "Couldn’t save this change. Check folder permissions before quitting.",
                    );
                }
                if u.enabled {
                    return timer(u.generation, 120);
                }
            }
            Event::Finished(g, state) if u.enabled && g == u.generation => {
                u.state = state;
                return timer(g, 86400);
            }
            Event::Progress(g, v) if u.enabled && g == u.generation => {
                u.state = State::Downloading(v)
            }
            Event::Answered(restart) => {
                u.asking = false;
                if restart
                    && u.enabled
                    && matches!(u.state, State::Ready(..))
                    && !self.quit_in_progress()
                {
                    return self.restart_to_update();
                }
            }
            Event::Timer(g) if g != u.generation => {}
            Event::Act | Event::Button | Event::Timer(_) if u.enabled && !u.busy() => {
                let manual = !matches!(event, Event::Timer(_));
                if let State::Ready(v, _) = &u.state {
                    let question = matches!(event, Event::Button).then(|| restart_question(v));
                    if !manual || u.asking || self.quit_in_progress() {
                        return Task::none();
                    }
                    return match question {
                        Some(question) => self.ask_restart(question),
                        None => self.restart_to_update(),
                    };
                }
                if manual && matches!(u.state, State::Download) {
                    return Task::perform(
                        prev::portal::open_uri(
                            "https://github.com/AOE-234/cove/releases/latest".into(),
                        ),
                        |_| Message::Nothing,
                    );
                }
                u.generation += 1;
                u.problem = None;
                u.silent = !manual;
                u.state = State::Checking;
                let generation = u.generation;
                let root = u.root.clone();
                let worker = prev::bg::spawn(move || {
                    Stage::check(root, generation).unwrap_or(State::Failed)
                });
                let check = Task::perform(
                    async move { worker.await.unwrap_or(State::Failed) },
                    move |s| Message::Updates(Event::Finished(generation, s)),
                );
                if matches!(event, Event::Act) {
                    self.settings_tab = settings_view::SettingsTab::General;
                    if let Some(id) = self.focused.or_else(|| self.windows.keys().next().copied())
                        && let Some(doc) = self.active(id)
                    {
                        return Task::batch([
                            check,
                            self.perform(doc, Action::Settings),
                            iced::widget::operation::snap_to(
                                settings_view::settings_scroll_id(id),
                                iced::widget::operation::RelativeOffset::START,
                            ),
                        ]);
                    }
                }
                return check;
            }
            _ => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_311_launch_proof_is_bound_to_nonce_build_path_and_version() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Updates");
        let stage = Stage::new(&root).unwrap();
        let app = tmp.path().join("ReaderTrial.app");
        let file = stage.dir.join("relaunch.toml");
        restart::save(&file, vec![]).unwrap();
        let nonce = "4bff208d-0955-409d-aa61-086910b5d721";
        let marker = stage.dir.join(format!("launch-ok-{nonce}"));
        let mut launch = serde_json::json!({"nonce":nonce,"version":"0.0.0","build":BUILD,"folder":stage.dir.file_name().unwrap().to_str(),"restart":true,"path":app,"fallback":{"version":VERSION,"build":BUILD}});
        let mut u = Updates::default();
        u.load(root.clone());
        let write = |body: &serde_json::Value| {
            atomic::write_checked(&root.join("launch.json"), body.to_string().as_bytes()).unwrap()
        };
        write(&launch);
        u.confirm(&app);
        assert!(!marker.exists());
        assert_eq!(u.restore.take(), Some(file.clone()));
        launch["version"] = VERSION.into();
        launch["build"] = "99.99".into();
        write(&launch);
        u.confirm(&app);
        assert!(!marker.exists());
        launch["build"] = BUILD.into();
        write(&launch);
        u.confirm(tmp.path());
        assert!(!marker.exists());
        u.confirm(&app);
        assert!(file.exists());
        let proof: serde_json::Value =
            serde_json::from_slice(&paths::read_regular(&marker, 1024).unwrap()).unwrap();
        assert_eq!(proof["nonce"], nonce);
        assert_eq!(proof["pid"], std::process::id());
        assert_eq!(proof["version"], VERSION);
        assert_eq!(proof["build"], BUILD);
    }

    #[test]
    fn update_311_offline_and_background_states_have_no_reader_row() {
        let mut u = Updates::default();
        for state in [
            State::Idle,
            State::Current,
            State::Checking,
            State::Downloading("0.14.24".into()),
            State::Offline,
            State::Download,
        ] {
            u.state = state;
            assert!(u.menu().1.is_none());
        }
        assert_eq!(u.menu().0, "Download Update…");
        u.state = State::Offline;
        assert_eq!(u.menu().0, "Check for Updates…");
        u.state = State::Failed;
        assert_eq!(u.menu().1.unwrap().0, "Update Failed");
        u.silent = true;
        assert!(u.menu().1.is_none());
    }

    #[test]
    fn update_319_a_clicked_check_that_finds_no_internet_shows_the_failed_mark() {
        let mut u = Updates {
            enabled: true,
            ..Updates::default()
        };
        for state in [State::Failed, State::Offline] {
            u.state = state;
            let (look, tip) = u.start_button().unwrap();
            assert!(matches!(look, Look::Failed));
            assert_eq!(tip, "Couldn't check. Click to try again");
        }
        u.silent = true;
        assert!(matches!(u.start_button().unwrap().0, Look::Idle));
    }
}
