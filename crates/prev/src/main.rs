#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

use std::path::PathBuf;

use iced::futures::channel::mpsc::UnboundedSender;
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
        .filter(|line| !line.contains("prev --mcp"))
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
                    println!("prev {}{build}", env!("CARGO_PKG_VERSION"));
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
    let sender = prev_app::event_channel();
    let _pressure = memory_pressure();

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

    if let Some(directory) = prev_store::paths::data_dir() {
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

    // Files Finder and the Dock hand the app, which macOS sends to the
    // running prev instead of starting another.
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

    {
        let sender = sender.clone();
        prev::dnd::set_accepted_mimes(prev::drag::accepted_types());
        prev::dnd::set_drag_handler(move |event| send(&sender, External::Drag(event)));
    }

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

#[expect(
    unsafe_code,
    reason = "Subscribe to the macOS warning and critical memory-pressure levels"
)]
fn memory_pressure() -> dispatch2::DispatchRetained<dispatch2::DispatchSource> {
    use dispatch2::{
        DispatchObject, DispatchSource, dispatch_source_memorypressure_flags_t as Level,
    };
    extern "C" fn notify(_: *mut std::ffi::c_void) {
        post(External::MemoryPressure);
    }
    let levels = Level::DISPATCH_MEMORYPRESSURE_WARN.0 | Level::DISPATCH_MEMORYPRESSURE_CRITICAL.0;
    // SAFETY: libdispatch's process-lifetime source type, zero handle for
    // memory pressure, default queue. The callback only posts a message.
    let source = unsafe {
        DispatchSource::new(
            std::ptr::addr_of!(dispatch2::_dispatch_source_type_memorypressure).cast_mut(),
            0,
            levels as usize,
            None,
        )
    };
    source.set_event_handler_f(notify);
    source.activate();
    source
}
