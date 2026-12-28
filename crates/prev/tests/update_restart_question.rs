//! The question the ↻ on Start asks before restarting to
//! update. Return means Restart; Later is the Cancel button, which
//! Escape presses while the sheet is up; there is no "Don't ask again".
//! AppKit needs the process main thread. This shows no window.

fn main() {
    prev_test_kit::on_main_thread(|| {
        #[cfg(feature = "public-updates")]
        macos::run();
    });
}

#[cfg(feature = "public-updates")]
mod macos {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlertSecondButtonReturn, NSApplication};
    use prev::app::updates::restart_question;
    use prev::trash_macos::alert;

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("test runs on the process main thread");
        NSApplication::sharedApplication(mtm).finishLaunching();
        let (question, later) = alert(mtm, &restart_question("0.14.25"));
        assert_eq!(
            question.messageText().to_string(),
            "Restart to update to Cove 0.14.25?"
        );
        assert_eq!(
            question.informativeText().to_string(),
            "Cove saves your work, restarts and reopens your files."
        );
        let buttons = question.buttons();
        let titles: Vec<String> = buttons.iter().map(|b| b.title().to_string()).collect();
        assert_eq!(titles, ["Restart", "Later"]);
        let restart = buttons.objectAtIndex(0);
        assert_eq!(restart.keyEquivalent().to_string(), "\r", "Return restarts");
        assert!(!restart.hasDestructiveAction());
        assert_eq!(
            later.title().to_string(),
            "Later",
            "Later is the Cancel button"
        );
        assert_eq!(later.tag(), NSAlertSecondButtonReturn, "Later answers no");
        assert!(!question.showsSuppressionButton(), "one plain question");

        println!("update_restart_question: ok");
    }
}
