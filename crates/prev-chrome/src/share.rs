//! Sharing a file: Windows' own Share window, a new email, the clipboard, and
//! the programs the reader chose, in the order they like.
//!
//! A file is handed over only while it exists and holds
//! every edit its window shows. When the window has edits it can write
//! itself, choosing a place to share to writes them first
//! ([`set_save_handler`]); the file goes once the app reports them written
//! ([`share_pending`]), and nothing goes if it cannot ([`drop_pending`]).

pub use crate::share_common::*;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use iced::widget::image::Handle;
use muda::{ContextMenu as _, IconMenuItem, MenuItem, PredefinedMenuItem, Submenu};
use prev_store::atomic::FileIdentity;

#[path = "share_copies.rs"]
pub mod copies;

/// What the ids of these menu items start with.
const PREFIX: &str = "share:";
const WINDOW: &str = "windows";
const MAIL: &str = "mail";
const COPY: &str = "copy";
const CUSTOMIZE: &str = "share:customize";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// Windows' Share window.
    Window,
    Mail,
    /// The file itself on the clipboard, to paste into a chat.
    Copy,
    App(PathBuf),
}

impl Target {
    fn id(&self) -> String {
        match self {
            Self::Window => WINDOW.into(),
            Self::Mail => MAIL.into(),
            Self::Copy => COPY.into(),
            Self::App(path) => app_id(path),
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Window => crate::fl!("share-windows"),
            Self::Mail => crate::fl!("share-email"),
            Self::Copy => crate::fl!("share-copy-file"),
            Self::App(path) => seen(path).name,
        }
    }
}

struct Pending {
    target: Target,
    path: PathBuf,
}

type PhotoFolder = Arc<tempfile::TempDir>;

/// A photo rendered to be shared, and the folder it lives in until it has been
/// copied.
type Rendered = (PathBuf, PhotoFolder);

#[derive(Default)]
struct State {
    menu: Option<Submenu>,
    document: Option<(usize, PathBuf, ShareStatus)>,
    /// The file the menu was last filled for.
    listed: Option<PathBuf>,
    apps: Vec<PathBuf>,
    order: Vec<String>,
    hidden: Vec<String>,
    /// A place chosen for a file whose edits are being written first.
    pending: Option<Pending>,
    /// While the menu is up for a rendered photo instead of its original.
    photo: Option<Rendered>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    /// How the app last settled a Share waiting for its file's edits:
    /// handed over (true) or dropped, for the tests.
    static SETTLED: Cell<Option<bool>> = const { Cell::new(None) };
    /// While the menu is up by itself. Windows goes on giving the app its
    /// messages then, and the menu library panics when a menu it shows is
    /// changed.
    static UP: Cell<bool> = const { Cell::new(false) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn take_settled() -> Option<bool> {
    SETTLED.take()
}

/// The file chosen in the menu, before any later window or tab switch.
pub fn pending_path() -> Option<PathBuf> {
    STATE.with_borrow(|state| state.pending.as_ref().map(|pending| pending.path.clone()))
}

pub fn is_pending() -> bool {
    STATE.with_borrow(|state| state.pending.is_some())
}

/// The app validated the originating document after its writes. Check the
/// original selection again and hand over the file, which may have been
/// renamed meanwhile, only as long as it is still the one `known`.
pub fn share_pending(requested: &Path, saved: &Path, known: &FileIdentity) {
    let (pending, menu) =
        STATE.with_borrow_mut(|state| (state.pending.take(), state.menu.is_some()));
    let shared = match pending {
        // Without its menu, as in the tests, there is nowhere to hand it to.
        None => !menu && known.require_at(saved).is_ok(),
        Some(pending) if pending.path != requested => false,
        // A program chosen by name gets only the file in front.
        Some(Pending {
            target: Target::App(_),
            ..
        }) if front().as_deref() != Some(saved) => false,
        Some(pending) => {
            let saved = saved.to_owned();
            hand_over(pending.target, saved.clone(), known.clone(), saved, None);
            true
        }
    };
    SETTLED.set(Some(shared));
}

/// The edits could not be written: nothing is shared.
pub fn drop_pending() {
    SETTLED.set(Some(false));
    STATE.with_borrow_mut(|state| state.pending = None);
}

/// Follows focus, the Settings overlay and the selection in an image window.
pub fn set_document(target: Option<(usize, &Path, ShareStatus)>) {
    STATE.with_borrow_mut(|state| {
        let known = state.document.as_ref();
        let known = known.map(|(surface, path, status)| (*surface, path.as_path(), *status));
        if known == target {
            return;
        }
        // A save that ends while the menu is open leaves its file the one
        // chosen there.
        if known.map(|(surface, path, _)| (surface, path))
            != target.map(|(surface, path, _)| (surface, path))
        {
            state.listed = None;
        }
        state.document = target.map(|(surface, path, status)| (surface, path.to_owned(), status));
    });
}

pub fn set_prefs(apps: &[PathBuf], order: &[String], hidden: &[String]) {
    STATE.with_borrow_mut(|state| {
        if state.apps != apps {
            state.apps = apps.to_vec();
            let apps = apps.to_vec();
            crate::bg::start(move || look_at(&apps));
        }
        if state.order != order {
            state.order = order.to_vec();
        }
        if state.hidden != hidden {
            state.hidden = hidden.to_vec();
        }
    });
}

fn front() -> Option<PathBuf> {
    let window = prev_windows::window::in_use()?;
    STATE.with_borrow(|state| front_file(window, state.document.as_ref()).map(Path::to_path_buf))
}

fn listed() -> Option<PathBuf> {
    let window = prev_windows::window::in_use()?;
    STATE.with_borrow(|state| match &state.photo {
        Some((photo, _)) => Some(photo.clone()),
        None => listed_file(window, state.document.as_ref()).map(Path::to_path_buf),
    })
}

/// What Cove shows of a program.
#[derive(Clone)]
struct Seen {
    kind: AppKind,
    name: String,
    /// For the menu, and for the Share Customizer.
    small: Option<prev_windows::shell::Picture>,
    large: Option<Handle>,
}

/// The reader's programs as last looked at. One may lie on a drive that has
/// gone, which must hold up neither the menu nor a window.
static SEEN: Mutex<BTreeMap<PathBuf, Seen>> = Mutex::new(BTreeMap::new());

fn all_seen() -> MutexGuard<'static, BTreeMap<PathBuf, Seen>> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Looks at the programs again. The name and icons of one that is still there
/// stay as they were read.
pub(crate) fn look_at(apps: &[PathBuf]) {
    use prev_windows::shell;
    for app in apps {
        let kind = app_kind(app);
        if all_seen().get(app).is_some_and(|seen| seen.kind == kind) {
            continue;
        }
        let there = kind != AppKind::Missing;
        let icon = |side| there.then(|| shell::icon(app, side)).flatten();
        let seen = Seen {
            kind,
            name: shell::name(app).map_or_else(|| short_name(app), without_ending),
            small: icon(16),
            large: icon(40).map(|(w, h, pixels)| Handle::from_rgba(w, h, pixels)),
        };
        all_seen().insert(app.clone(), seen);
    }
}

/// The program as last seen, or as its file's name says.
fn seen(app: &Path) -> Seen {
    let seen = all_seen().get(app).cloned();
    seen.unwrap_or_else(|| Seen {
        kind: AppKind::Ordinary,
        name: short_name(app),
        small: None,
        large: None,
    })
}

/// The places to share to, in the reader's order, those they hid left out.
fn targets(apps: &[PathBuf], order: &[String], hidden: &[String]) -> Vec<Target> {
    let mut targets = vec![Target::Window, Target::Mail, Target::Copy];
    targets.extend(
        apps.iter()
            .filter(|app| seen(app).kind != AppKind::Missing)
            .cloned()
            .map(Target::App),
    );
    targets.retain(|target| !hidden.contains(&target.id()));
    targets.sort_by_key(|target| {
        order
            .iter()
            .position(|id| *id == target.id())
            .unwrap_or(usize::MAX)
    });
    targets
}

/// Makes the Share submenu, for the File menu.
pub fn make_menu(title: &str) -> Submenu {
    let menu = Submenu::new(title, false);
    STATE.with_borrow_mut(|state| state.menu = Some(menu.clone()));
    crate::bg::start(|| {
        copies::tidy();
        crate::drag::clean_up_after_crashes();
    });
    menu
}

/// Lists the places to share to now, as the menu opens.
pub fn refresh_menu() {
    if UP.get() {
        return;
    }
    let file = listed();
    STATE.with_borrow_mut(|state| {
        let Some(menu) = state.menu.clone() else {
            return;
        };
        while menu.remove_at(0).is_some() {}
        menu.set_enabled(file.is_some());
        if file.is_some() {
            let targets = targets(&state.apps, &state.order, &state.hidden);
            let apps = state.apps.clone();
            crate::bg::start(move || look_at(&apps));
            let any = !targets.is_empty();
            let mut services = false;
            for target in targets {
                let id = format!("{PREFIX}{}", target.id());
                // The menu takes a single & as the mark of a key.
                let shown = |name: String| name.replace('&', "&&");
                let Target::App(app) = &target else {
                    services = true;
                    let _ = menu.append(&MenuItem::with_id(id, shown(target.name()), true, None));
                    continue;
                };
                let app = seen(app);
                if state.order.is_empty() && std::mem::take(&mut services) {
                    let _ = menu.append(&PredefinedMenuItem::separator());
                }
                let icon = app
                    .small
                    .and_then(|(w, h, pixels)| muda::Icon::from_rgba(pixels, w, h).ok());
                let _ = menu.append(&IconMenuItem::with_id(
                    id,
                    shown(app.name),
                    true,
                    icon,
                    None,
                ));
            }
            if any {
                let _ = menu.append(&PredefinedMenuItem::separator());
            }
            let customize = crate::fl!("share-customize");
            let _ = menu.append(&MenuItem::with_id(CUSTOMIZE, customize, true, None));
        }
        state.listed = file;
    });
}

/// Whether the menu item `id` was one of these, and so is dealt with.
pub fn chosen(id: &str) -> bool {
    if id == CUSTOMIZE {
        emit(Event::Customize);
        return true;
    }
    let Some(id) = id.strip_prefix(PREFIX) else {
        return false;
    };
    let target = match id {
        WINDOW => Target::Window,
        MAIL => Target::Mail,
        COPY => Target::Copy,
        app => {
            let known =
                STATE.with_borrow(|state| state.apps.iter().find(|p| app_id(p) == app).cloned());
            match known {
                Some(path) => Target::App(path),
                None => return true,
            }
        }
    };
    perform(target);
    true
}

fn perform(target: Target) {
    let Some(path) = listed() else {
        return;
    };
    // A file that came to the front after the menu opened is not the one the
    // reader chose to share.
    let (chosen, photo, shown) = STATE.with_borrow(|state| {
        let chosen = state.pending.is_none() && state.listed.as_ref() == Some(&path);
        let shown = state.document.as_ref().map(|(_, shown, _)| shown.clone());
        (chosen, state.photo.clone(), shown)
    });
    if !chosen {
        return;
    }
    if let Some((_, folder)) = photo {
        // Nothing but Cove knows of a rendered photo.
        if let Ok(known) = FileIdentity::of_path(&path) {
            let shown = shown.unwrap_or_else(|| path.clone());
            hand_over(target, path, known, shown, Some(folder));
        }
        return;
    }
    // The window writes what it holds first, edits the document thread has
    // not answered for yet included.
    let handler = SAVE_HANDLER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handler) = &*handler {
        STATE.with_borrow_mut(|state| state.pending = Some(Pending { target, path }));
        handler();
    }
}

fn notice(path: &Path, text: String) {
    emit(Event::Notice {
        path: path.to_owned(),
        text,
    });
}

/// Gives the file away, as long as it is the one `known`. The window showing
/// `shown` is told what became of it; `folder` is a rendered photo's.
///
/// Windows' Share window, an email and the clipboard take a file whenever
/// they come to it, so they get a copy of its own, checked as it is made. A
/// program the reader chose opens the file itself, as from Explorer: what
/// they change there must not end up in a copy.
fn hand_over(
    target: Target,
    path: PathBuf,
    known: FileIdentity,
    shown: PathBuf,
    folder: Option<PhotoFolder>,
) {
    let window = prev_windows::window::in_use().unwrap_or_default();
    let name = path.file_name().unwrap_or_default().to_owned();
    let file = name.to_string_lossy().into_owned();
    let app = matches!(target, Target::App(_)).then(|| target.name());
    let refused = move |shown: &Path, error: std::io::Error| {
        let (file, error) = (file.as_str(), error.to_string());
        let said = match app {
            Some(app) => crate::fl!("share-app-failed", file = file, app = app, error = error),
            None => crate::fl!("share-failed", file = file, error = error),
        };
        notice(shown, said);
    };
    if target == Target::Window {
        let unseen = shown.clone();
        let copy = move || {
            let _kept = folder;
            copies::make(&path, &known).map_err(|error| error.to_string())
        };
        let sheet = prev_windows::share::sheet(window, &name, copy, move || {
            notice(&unseen, crate::fl!("share-no-window"));
        });
        if let Err(error) = sheet {
            refused(&shown, error);
        }
        return;
    }
    crate::bg::start(
        move || match give(target, &path, &known, folder.is_some(), window) {
            Ok(Some(said)) => notice(&shown, said),
            Ok(None) => {}
            Err(error) => refused(&shown, error),
        },
    );
}

/// The rest of [`hand_over`], off the window's thread, and what there is to
/// tell the reader. `rendered` says that the file goes once this is done.
fn give(
    target: Target,
    path: &Path,
    known: &FileIdentity,
    rendered: bool,
    window: usize,
) -> std::io::Result<Option<String>> {
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    match target {
        Target::Window => {}
        Target::Mail => {
            let copy = copies::make(path, known)?;
            // The mail program keeps this waiting while the email is open.
            if !prev_windows::share::email(window, &copy) {
                let said = crate::fl!("share-no-email", file = file.as_ref());
                return Ok(Some(said));
            }
        }
        Target::Copy => {
            use prev_windows::clipboard::{Clipboard, FILES, files};
            let block = files(&[&copies::make(path, known)?]);
            Clipboard::open()?.replace(&[(FILES, &block)])?;
        }
        Target::App(app) => {
            let own = if rendered {
                copies::make(path, known)?
            } else {
                path.to_owned()
            };
            let kind = app_kind(&app);
            if kind == AppKind::Missing {
                let missing = crate::fl!("settings-share-missing");
                return Err(std::io::Error::other(missing));
            }
            known.require_at(path)?;
            if kind != AppKind::Web {
                prev_windows::share::open_with(&app, Some(&own))?;
                return Ok(None);
            }
            prev_windows::share::open_with(&app, None)?;
            let _ = prev_windows::shell::reveal(&own);
            let said = crate::fl!(
                "share-web-app-notice",
                app = seen(&app).name,
                file = file.as_ref()
            );
            return Ok(Some(said));
        }
    }
    Ok(None)
}

/// Shares a rendered photo from the same menu.
pub fn present_photo_copy(surface: usize, path: &Path, folder: PhotoFolder) {
    if prev_windows::window::in_use() != Some(surface) || !path.is_file() {
        return;
    }
    let photo = (path.to_owned(), folder);
    prev_windows::window::later(surface, move || {
        STATE.with_borrow_mut(|state| state.photo = Some(photo));
        show_menu(surface, Some(crate::title_bar::PDF_BAR_HEIGHT));
        STATE.with_borrow_mut(|state| (state.photo, state.listed) = (None, None));
    });
}

/// Half the width of a bar button: the pointer is somewhere on Share, so
/// its left edge is taken as this far back.
const SHARE_BUTTON_HALF: f64 = 16.;

/// Opens the Share menu in the window whose button was pressed: under the
/// bar for a press on it, or at the pointer from a right-click menu. It
/// opens once the app is done with the press, so that windows can be drawn
/// while it is up.
pub fn present_share_menu(surface: usize, bar_bottom: Option<f32>) {
    prev_windows::window::later(surface, move || show_menu(surface, bar_bottom));
}

#[expect(
    unsafe_code,
    reason = "The menu library asks for a live window of this thread"
)]
fn show_menu(surface: usize, bar_bottom: Option<f32>) {
    if prev_windows::window::in_use() != Some(surface) {
        return;
    }
    refresh_menu();
    let Some(menu) = STATE.with_borrow(|state| state.menu.clone()) else {
        return;
    };
    let at = prev_windows::pointer::over(surface).map(|(x, y)| {
        let (x, y) = match bar_bottom.map(f64::from).filter(|bottom| y <= *bottom) {
            Some(bottom) => ((x - SHARE_BUTTON_HALF).max(0.), bottom),
            None => (x, y),
        };
        muda::dpi::Position::Logical(muda::dpi::LogicalPosition::new(x, y))
    });
    let before = UP.replace(true);
    // SAFETY: the app gives its own window, on the thread that made it.
    // Windows keeps the menu on the screen, and turns it to the other side
    // where there is no room.
    unsafe { menu.show_context_menu_for_hwnd(surface as isize, at) };
    UP.set(before);
}

/// The built-in places to share to and the reader's programs, for the
/// Share Customizer sheet.
pub fn customizer_entries(apps: &[PathBuf], order: &[String]) -> Vec<ShareEntry> {
    let own = |target: Target, symbol| ShareEntry {
        id: target.id(),
        label: target.name(),
        symbol: Some(symbol),
        app_path: None,
        kind: None,
        present: true,
    };
    let mut entries = vec![
        own(Target::Window, "square.and.arrow.up"),
        own(Target::Mail, "envelope"),
        own(Target::Copy, "doc.on.doc"),
    ];
    entries.extend(apps.iter().map(|path| {
        let app = seen(path);
        ShareEntry {
            id: app_id(path),
            label: app.name,
            symbol: None,
            app_path: Some(path.clone()),
            kind: Some(app.kind),
            present: app.kind != AppKind::Missing,
        }
    }));
    order_entries(&mut entries, order);
    entries
}

/// What kind of program a path leads to. The shortcut to a web app that
/// Chrome or Edge installed runs the browser's helper for those, called
/// `chrome_proxy.exe` or `msedge_proxy.exe`.
pub fn app_kind(path: &Path) -> AppKind {
    let is = |wanted: &str| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(wanted))
    };
    if !(is("exe") || is("lnk")) || !path.is_file() {
        return AppKind::Missing;
    }
    let named = |path: &Path| short_name(path).to_lowercase();
    if is("lnk")
        && prev_windows::shell::leads_to(path).is_some_and(|to| named(&to).ends_with("_proxy"))
    {
        return AppKind::Web;
    }
    let browsers = [
        "chrome",
        "google chrome",
        "msedge",
        "microsoft edge",
        "firefox",
        "brave",
        "opera",
    ];
    if browsers.contains(&named(path).as_str()) {
        AppKind::Browser
    } else {
        AppKind::Ordinary
    }
}

fn short_name(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What Explorer calls a program, whose ending it may show.
fn without_ending(name: String) -> String {
    let short = name
        .strip_suffix(".lnk")
        .or_else(|| name.strip_suffix(".exe"));
    short.unwrap_or(&name).to_owned()
}

/// A program's icon, once it has been looked at.
pub fn app_icon_handle(path: &Path) -> Option<Handle> {
    seen(path).large
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_follows_the_readers_order_and_leaves_out_what_they_hid() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Zoom.exe");
        std::fs::write(&app, "MZ").unwrap();
        let gone = folder.path().join("Gone.exe");
        let apps = [app.clone(), gone];
        // Until they have been looked at, all are listed by their files.
        assert_eq!(targets(&apps, &[], &[]).len(), 5);
        look_at(&apps);
        let usual = targets(&apps, &[], &[]);
        assert_eq!(
            usual,
            [
                Target::Window,
                Target::Mail,
                Target::Copy,
                Target::App(app.clone())
            ]
        );
        let mine = targets(&apps, &[app_id(&app), COPY.into()], &[MAIL.into()]);
        assert_eq!(
            mine,
            [Target::App(app.clone()), Target::Copy, Target::Window]
        );
        // One that has been removed since goes at the next look.
        std::fs::remove_file(&app).unwrap();
        look_at(&apps);
        assert_eq!(targets(&apps, &[], &[]).len(), 3);
    }

    #[test]
    fn a_save_that_ends_while_the_menu_is_open_keeps_the_choice() {
        let listed = |now: Option<&Path>| {
            STATE.with_borrow_mut(|state| std::mem::replace(&mut state.listed, now.map(Into::into)))
        };
        let quiz = Path::new("Quiz.pdf");
        let unsaved = ShareStatus {
            edited: 2,
            saved: 1,
            ..ShareStatus::default()
        };
        let written = ShareStatus {
            saved: 2,
            ..unsaved
        };
        set_document(Some((7, quiz, unsaved)));
        listed(Some(quiz));
        set_document(Some((7, quiz, written)));
        assert_eq!(listed(Some(quiz)).as_deref(), Some(quiz));
        // Another window or file in front is not the one that was listed.
        for other in [(8, quiz), (8, Path::new("Quiz 2.pdf"))] {
            set_document(Some((other.0, other.1, written)));
            assert_eq!(listed(Some(quiz)), None);
        }
    }

    #[test]
    fn web_apps_browsers_and_programs_are_told_apart() {
        let folder = tempfile::tempdir().unwrap();
        for (app, helper) in [("Canvas", "chrome_proxy"), ("Gmail", "msedge_proxy")] {
            let helper = folder.path().join(helper).with_extension("exe");
            let link = folder.path().join(app).with_extension("lnk");
            std::fs::write(&helper, "").unwrap();
            prev_windows::shell::shortcut(&link, &helper, app, app).unwrap();
            assert_eq!(app_kind(&link), AppKind::Web, "{app}");
        }
        for (path, kind) in [
            (folder.path().join("msedge.exe"), AppKind::Browser),
            (folder.path().join("Outlook.lnk"), AppKind::Ordinary),
        ] {
            assert_eq!(app_kind(&path), AppKind::Missing);
            std::fs::write(&path, "").unwrap();
            assert_eq!(app_kind(&path), kind, "{}", path.display());
        }
        let notes = folder.path().join("notes.txt");
        std::fs::write(&notes, "").unwrap();
        assert_eq!(app_kind(&notes), AppKind::Missing);
    }
}
