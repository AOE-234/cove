// Release builds on Windows open no console window; see attach_console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

mod app;

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
#[cfg(any(unix, windows))]
use prev::instance::{self, Role};
use prev::{omarchy, ui};

/// Events from background threads, delivered through a subscription.
#[derive(Debug, Clone)]
pub(crate) enum External {
    OpenPaths(Vec<PathBuf>),
    #[cfg(target_os = "macos")]
    OpenRecentInNewTab(PathBuf),
    #[cfg(target_os = "macos")]
    OpenRecentInNewWindow(PathBuf),
    #[cfg(target_os = "macos")]
    OpenFinderInNewWindow,
    #[cfg(target_os = "macos")]
    RecentsCleared,
    /// The Move to Trash warning with this number was answered: whether
    /// to move the files, and whether "Don't ask again" was ticked.
    #[cfg(target_os = "macos")]
    TrashAnswered(u64, bool, bool),
    #[cfg(target_os = "macos")]
    SystemQuitRequested,
    /// A menu bar item was chosen.
    #[cfg(target_os = "macos")]
    Menu(prev::shortcuts::Action),
    #[cfg(target_os = "macos")]
    RecordedKey(iced::window::Id, iced::keyboard::Key, iced::keyboard::Modifiers),
    /// File > Share chose a service for the front window's file, whose
    /// edits are to be written first.
    #[cfg(target_os = "macos")]
    SaveForShare,
    #[cfg(target_os = "macos")]
    Share(prev::share_macos::Event),
    OmarchyThemeChanged,
    Drag(prev::dnd::DragEvent),
    /// A request on the control channel, for `prev --mcp` and other
    /// clients.
    Control(prev::control::Call),
    /// What a window's assistant chat or one of its tool calls said.
    Assistant(app::DocId, app::assistant::Heard),
}

static EXTERNAL_EVENTS: Mutex<Option<UnboundedReceiver<External>>> = Mutex::new(None);
static EXTERNAL_SENDER: OnceLock<UnboundedSender<External>> = OnceLock::new();

/// Sends `event` to the app from any thread.
pub(crate) fn post(event: External) {
    if let Some(sender) = EXTERNAL_SENDER.get() {
        send(sender, event);
    }
}

fn main() -> iced::Result {
    // A preview helper, started by prev itself to make one recent file's
    // preview from its standard input: first, before anything else prev
    // does (the single instance, settings, stores, fonts, the menu).
    #[cfg(target_os = "macos")]
    {
        let mut args = std::env::args_os().skip(1);
        if prev::preview_helper::asked(args.next().as_deref()) {
            let rest: Vec<_> = args.collect();
            std::process::exit(prev::preview_helper::helper_main(&rest));
        }
    }
    #[cfg(windows)]
    attach_console();
    // The input language Windows keeps for this thread, where iced runs.
    #[cfg(windows)]
    prev::input::remember_interface_thread();
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut options_done = false;
    for argument in std::env::args_os().skip(1) {
        if !options_done {
            match argument.to_str() {
                Some("-h" | "--help") => {
                    println!("{}", prev::fl!("usage-help"));
                    return Ok(());
                }
                Some("-V" | "--version") => {
                    let build = if prev_store::paths::PRODUCTION {
                        concat!(" (", env!("PREV_COMMIT"), ")")
                    } else {
                        concat!(
                            " (dev build, ",
                            env!("PREV_COMMIT"),
                            ", ",
                            env!("PREV_BUILT"),
                            " UTC)"
                        )
                    };
                    println!("prev {}{build}", env!("CARGO_PKG_VERSION"));
                    return Ok(());
                }
                Some("--mcp") => {
                    if let Err(error) = prev::mcp::run() {
                        eprintln!("prev: {error}");
                        std::process::exit(1);
                    }
                    return Ok(());
                }
                Some("--") => {
                    options_done = true;
                    continue;
                }
                Some(option) if option.starts_with('-') && option.len() > 1 => {
                    eprintln!(
                        "prev: unknown option {option}\n\n{}\n",
                        prev::fl!("usage-help")
                    );
                    std::process::exit(2);
                }
                _ => {}
            }
        }
        paths.push(PathBuf::from(argument));
    }
    let (sender, receiver) = mpsc::unbounded();
    let _ = EXTERNAL_SENDER.set(sender.clone());

    #[cfg(unix)]
    if let Some(socket) =
        prev_store::paths::runtime_dir().map(|dir| dir.join(instance::SOCKET_NAME))
    {
        match instance::claim_or_forward(&socket, &paths) {
            Ok(Role::Forwarded) => return Ok(()),
            Ok(Role::Primary(listener)) => {
                let files = sender.clone();
                listener.spawn(move |paths| send(&files, External::OpenPaths(paths)));
                serve_control(&sender);
            }
            Err(error) => eprintln!("prev: running without single instance: {error}"),
        }
    }

    #[cfg(windows)]
    match instance::claim_or_forward(&instance::pipe_name(), &paths) {
        Ok(Role::Forwarded) => return Ok(()),
        Ok(Role::Primary(listener)) => {
            let files = sender.clone();
            listener.spawn(move |paths| send(&files, External::OpenPaths(paths)));
            serve_control(&sender);
        }
        Err(error) => eprintln!("prev: running without single instance: {error}"),
    }

    #[cfg(target_os = "macos")]
    if let Some(directory) = prev_store::paths::data_dir() {
        prev_frame_timing::start(directory, env!("PREV_COMMIT"));
    }

    // The system's font list, read on a thread of its own while the rest
    // starts up rather than during the first window's first layout. The
    // interface waits for it there only if it is not ready yet.
    let _ = std::thread::Builder::new()
        .name("prev-fonts".into())
        .spawn(|| {
            let _ = iced::advanced::graphics::text::font_system();
        });

    // Files Finder and the Dock hand the app, which macOS sends to the
    // running prev instead of starting another.
    #[cfg(target_os = "macos")]
    {
        prev::title_bar_macos::disable_automatic_window_tabbing();
        prev_frame_timing::set_render_result_filter(|message| {
            use prev::pdf::{viewer::PdfMessage, window::Message::Viewer};
            let app::Message::Pdf(id, Viewer(mut_ref)) = message.downcast_ref::<app::Message>()?
            else {
                return None;
            };
            let mut result = mut_ref;
            while let PdfMessage::Fresh(_, inner) = result {
                result = inner;
            }
            matches!(
                result,
                PdfMessage::DisplayReady(..)
                    | PdfMessage::PreviewReady(..)
                    | PdfMessage::TileReady(..)
                    | PdfMessage::TextReady(..)
                    | PdfMessage::LinksReady(..)
            )
            .then(|| app::paced_window(*id))
            .flatten()
        });
        prev_frame_timing::set_external_command_filter(|message| {
            matches!(
                message.downcast_ref::<app::Message>(),
                Some(app::Message::External(
                    External::Control(_)
                        | External::Assistant(_, _)
                        | External::OpenPaths(_)
                        | External::OpenRecentInNewTab(_)
                        | External::OpenRecentInNewWindow(_)
                        | External::OpenFinderInNewWindow
                        | External::SaveForShare
                        | External::SystemQuitRequested
                ))
            )
        });
        let files = sender.clone();
        winit::platform::open_files::set_handler(move |paths| {
            send(&files, External::OpenPaths(paths))
        });
        let termination = sender.clone();
        winit::platform::termination::set_handler(move || {
            send(&termination, External::SystemQuitRequested)
        });
        let menu = sender.clone();
        prev::menu_macos::set_handler(move |action| send(&menu, External::Menu(action)));
        prev::share_macos::set_save_handler(|| post(External::SaveForShare));
        prev::share_macos::set_event_handler(|event| post(External::Share(event)));
        prev::recents_macos::enable_durable_store();
        prev::recents_macos::set_handler(|event| match event {
            prev::recents_macos::Event::OpenInNewTab(path) => {
                post(External::OpenRecentInNewTab(path))
            }
            prev::recents_macos::Event::OpenInNewWindow(path) => {
                post(External::OpenRecentInNewWindow(path))
            }
            prev::recents_macos::Event::OpenFinderInNewWindow => {
                post(External::OpenFinderInNewWindow)
            }
            prev::recents_macos::Event::Cleared => post(External::RecentsCleared),
        });
    }

    let omarchy_dir = omarchy::current_theme_dir();
    if let Some(dir) = omarchy_dir.clone() {
        let sender = sender.clone();
        omarchy::watch(dir, move || send(&sender, External::OmarchyThemeChanged));
    }
    {
        let sender = sender.clone();
        prev::dnd::set_accepted_mimes(prev::drag::accepted_types());
        prev::dnd::set_drag_handler(move |event| send(&sender, External::Drag(event)));
    }
    *EXTERNAL_EVENTS.lock().unwrap() = Some(receiver);

    iced::daemon(
        move || app::Prev::boot(paths.clone(), omarchy_dir.clone()),
        app::Prev::update,
        app::Prev::view,
    )
    .settings(iced::Settings {
        fonts: ui::reading::fonts()
            .chain([std::borrow::Cow::Borrowed(prev::pdf::signature::FONT_FILE)])
            .collect(),
        default_font: ui::font::TEXT,
        default_text_size: ui::font::DEFAULT_SIZE.into(),
        antialiasing: true,
        ..iced::Settings::default()
    })
    .title(app::Prev::title)
    .theme(app::Prev::theme)
    .subscription(app::Prev::subscription)
    .run()
}

/// Writes `--help` and `--version` output to the terminal prev was started
/// from: an app without a console window has nowhere else to print.
#[cfg(windows)]
#[allow(unsafe_code, reason = "Attach to the parent Windows console for command-line output")]
fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: takes no pointers; fails harmlessly when there is no parent
    // console or one is already attached.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn send(sender: &UnboundedSender<External>, event: External) {
    let _ = sender.unbounded_send(event);
}

/// Opens the control channel, whose calls the app answers. prev runs
/// without it if it cannot be opened.
fn serve_control(sender: &UnboundedSender<External>) {
    let sender = sender.clone();
    let opened = prev::control::address()
        // A call the app can no longer take is dropped, which answers it
        // with an error.
        .and_then(|address| {
            prev::control::serve(address, move |call| send(&sender, External::Control(call)))
        });
    if let Err(error) = opened {
        eprintln!("prev: running without the control channel: {error}");
    }
}

/// Hands the receiver to the subscription once.
fn external_events() -> impl iced::futures::Stream<Item = External> {
    let receiver = EXTERNAL_EVENTS.lock().unwrap().take();
    iced::futures::StreamExt::flatten(iced::futures::stream::iter(receiver))
}
