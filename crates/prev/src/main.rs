// Release builds open no console window; see `attach_console`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

use std::path::PathBuf;

use prev::instance::{self, Role};
use prev::ui;
use prev_app::post;
use prev_app::{External, app, send};

fn usage_help() -> String {
    let help = prev::fl!("usage-help");
    // Each locale lists the MCP example separately and the multi-line option last.
    #[cfg(not(feature = "mcp"))]
    let help = help
        .lines()
        .take_while(|line| !line.trim_start().starts_with("--mcp"))
        .filter(|line| !line.contains("Cove --mcp"))
        .collect::<Vec<_>>()
        .join("\n");
    help
}

#[test]
fn usage_help_matches_mcp_feature() {
    let help = usage_help();
    assert!(help.contains("--version"));
    assert_eq!(help.contains("--mcp"), cfg!(feature = "mcp"));
}

fn main() -> iced::Result {
    prev_windows::trust_only_system_libraries();
    // Only to print an answer there. A program that belongs to a terminal
    // ends with it, edits and all, when the terminal's window closes.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|word| word.to_string_lossy().starts_with('-'))
    {
        prev_windows::system::attach_console();
    }
    // The input language Windows keeps for this thread, where iced runs.
    prev::input::remember_interface_thread();
    prev_windows::trace::mark("main");
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut options_done = false;
    for argument in std::env::args_os().skip(1) {
        if !options_done {
            match argument.to_str() {
                Some("-h" | "--help") => {
                    println!("{}", usage_help());
                    return Ok(());
                }
                Some("-V" | "--version") => {
                    let build = if prev_store::paths::PRODUCTION {
                        format!(" ({})", prev_app::COMMIT)
                    } else {
                        format!(
                            " (dev build, {}, {} UTC)",
                            prev_app::COMMIT,
                            prev_app::BUILT
                        )
                    };
                    println!("Cove {}{build}", prev_app::VERSION);
                    return Ok(());
                }
                Some("--mcp") => {
                    #[cfg(feature = "mcp")]
                    {
                        if let Err(error) = prev::mcp::run() {
                            eprintln!("prev: {error}");
                            std::process::exit(1);
                        }
                        return Ok(());
                    }
                    #[cfg(not(feature = "mcp"))]
                    {
                        eprintln!(
                            "prev: This build doesn't include --mcp. Rebuild with --features mcp to enable it."
                        );
                        std::process::exit(2);
                    }
                }
                #[cfg(feature = "public-updates")]
                Some("--update") => {
                    let words: Vec<_> = std::env::args_os().skip(2).collect();
                    let done = prev::updater::run(&words);
                    std::process::exit(i32::from(done.is_err()));
                }
                Some(step @ ("--install" | "--uninstall")) => {
                    prev::install::run(step == "--install");
                    return Ok(());
                }
                Some("--") => {
                    options_done = true;
                    continue;
                }
                Some(option) if option.starts_with('-') && option.len() > 1 => {
                    eprintln!("prev: unknown option {option}\n\n{}\n", usage_help());
                    std::process::exit(2);
                }
                _ => {}
            }
        }
        paths.push(PathBuf::from(argument));
    }
    if paths.is_empty() && prev::install::offered() {
        return Ok(());
    }
    prev::install::tidy();
    #[cfg(feature = "trials")]
    if let Some(after) = std::env::var("COVE_LOSE_GRAPHICS")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(after));
            println!("trial: {}", prev_windows::graphics::lose());
        });
    }
    #[cfg(feature = "trials")]
    if let Some(after) = std::env::var("COVE_CRASH")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        prev_windows::trace::crash_in(after);
    }
    let sender = prev_app::event_channel();
    prev_windows::system::watch_memory(|| post(External::MemoryPressure));

    let address = prev_store::paths::data_dir().map(|dir| instance::name(&dir));
    if let Some(address) = address {
        match instance::claim_or_forward(&address, &paths) {
            Ok(Role::Forwarded) => return Ok(()),
            Ok(Role::Primary(listener)) => {
                let files = sender.clone();
                listener.spawn(move |paths| send(&files, External::OpenPaths(paths)));
                #[cfg(feature = "mcp")]
                serve_control(&sender);
            }
            Err(error) => eprintln!("prev: running without single instance: {error}"),
        }
    }
    // Takes the longest of all that has to happen before there is a picture.
    iced_wgpu::window::compositor::get_ready();

    if let Some(directory) = prev_store::paths::data_dir() {
        // Not there yet the first time Cove runs on a PC.
        let _ = std::fs::create_dir_all(&directory);
        prev::crash_note::start(&directory);
        prev_frame_timing::start(directory, prev_app::COMMIT);
    }

    // The system's font list, read on a thread of its own while the rest
    // starts up rather than during the first window's first layout. The
    // interface waits for it there only if it is not ready yet.
    let _ = std::thread::Builder::new()
        .name("prev-fonts".into())
        .spawn(|| {
            let _ = iced::advanced::graphics::text::font_system();
        });

    before_the_first_window();
    prev_windows::session::set_handler(prev::fl!("app-still-saving"), || {
        post(External::SystemQuitRequested)
    });
    let menu = sender.clone();
    prev::menu::set_handler(move |action| send(&menu, External::Menu(action)));
    prev::share::set_save_handler(|| post(External::SaveForShare));
    prev::share::set_event_handler(|event| post(External::Share(event)));
    prev::recents::enable_durable_store();
    prev::recents::set_handler(|event| match event {
        prev::recents::Event::OpenInNewTab(path) => post(External::OpenRecentInNewTab(path)),
        prev::recents::Event::OpenInNewWindow(path) => post(External::OpenRecentInNewWindow(path)),
        prev::recents::Event::OpenExplorerInNewWindow => post(External::OpenExplorerInNewWindow),
        prev::recents::Event::Cleared => post(External::RecentsCleared),
    });

    prev::dnd::set_accepted_mimes(prev::drag::accepted_types());
    prev::dnd::set_drag_handler(move |event| send(&sender, External::Drag(event)));

    prev_windows::trace::mark("ready to run");
    iced::daemon(
        move || app::Prev::boot(paths.clone()),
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

/// Opens the control channel, whose calls the app answers. prev runs
/// without it if it cannot be opened.
#[cfg(feature = "mcp")]
fn serve_control(sender: &iced::futures::channel::mpsc::UnboundedSender<External>) {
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

/// What Windows is told, and asked, before there is anything to see.
fn before_the_first_window() {
    // Windows groups the windows and recent files under this name.
    prev_windows::shell::set_app_id(prev::default_app::ID);
    prev_windows::window::on_settings(prev::ui::notifications::changed);
    // Pages are drawn in the display's own colours. Reading the profile takes
    // a moment the first page can spare: nothing is drawn before this is done.
    if let Some(profile) = prev_windows::display::main_profile() {
        let _ = prev_pdf::use_screen_profile(&profile);
    }
}
