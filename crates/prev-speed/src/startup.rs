//! Fresh process to the first software draw of an empty Start screen.
//! Excludes AppKit, session restore, Recents, GPU presentation and teardown.
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Instant;

use iced::advanced::renderer::Headless;
use iced_runtime::user_interface::UserInterface;
use prev::app::Content;

pub fn run(rounds: usize) {
    let exe = std::env::current_exe().expect("prev-speed path");
    let mut times = Vec::new();
    for _ in 0..rounds.max(1) {
        let home = tempfile::tempdir().expect("isolated HOME");
        let start = Instant::now();
        let mut child = crate::home::run_in(&mut Command::new(&exe), home.path())
            .arg("startup-sample")
            .stdout(Stdio::piped())
            .spawn()
            .expect("start sample");
        let mut ready = String::new();
        let mut pipe = BufReader::new(child.stdout.take().unwrap());
        let read = pipe.read_line(&mut ready);
        let elapsed = start.elapsed();
        let status = child.wait().expect("finish sample");
        drop(home);
        if !status.success() || read.is_err() || ready.trim() != "drawn" {
            eprintln!("Start screen sample failed ({status})");
            std::process::exit(1);
        }
        times.push(crate::ms(elapsed));
    }
    println!(
        "Start screen (fresh process, headless): {}",
        crate::stats::format_ms(&times)
    );
}

pub fn sample() {
    let home = prev_store::paths::home();
    if !home.is_some_and(|path| {
        path.parent() == Some(std::env::temp_dir().as_path())
            && path.read_dir().is_ok_and(|mut dir| dir.next().is_none())
    }) {
        eprintln!("startup-sample requires a new, empty temporary HOME");
        std::process::exit(2);
    }
    let mut app = prev::Prev::with_settings(Default::default(), None, None);
    app.refresh_theme();
    // Only construct the window state. Never dispatch the native open task.
    drop(app.open_window(Content::Start(Default::default())));
    let (&id, window) = app.windows.first_key_value().unwrap();
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        prev::ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .expect("software renderer");
    let mut ui = UserInterface::build(app.view(id), window.size, Default::default(), &mut renderer);
    ui.draw(
        &mut renderer,
        &app.theme,
        &Default::default(),
        iced::mouse::Cursor::Unavailable,
    );
    println!("drawn");
}
