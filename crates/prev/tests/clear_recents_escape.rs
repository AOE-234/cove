//! Wish 176: Escape closes the Clear Recents warning with nothing cleared.
//! Return is the warning's Cancel key, as its default button, and AppKit
//! then gives Escape to nothing; while the warning is up, Cove watches
//! for Escape and presses Cancel. AppKit events need the process main
//! thread, so this runs without the test harness, and shows no window.

fn main() {
    #[cfg(target_os = "macos")]
    macos::run();
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSAlertSecondButtonReturn, NSApplication, NSButton, NSButtonType, NSEvent, NSEventMask,
        NSEventModifierFlags, NSEventType,
    };
    use objc2_foundation::{NSPoint, NSString};
    use prev::recents_macos::{EscapeCancels, clear_question};

    const ESCAPE: u16 = 53;
    const A_KEY: u16 = 0;

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("test runs on the process main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.finishLaunching();
        let (alert, cancel) = clear_question(mtm);
        let cancel_tag = cancel.tag();
        assert_eq!(
            cancel_tag, NSAlertSecondButtonReturn,
            "Cancel is the warning's second button"
        );
        assert_eq!(
            cancel.keyEquivalent().to_string(),
            "\r",
            "Return is Cancel's key"
        );
        assert!(
            alert
                .buttons()
                .iter()
                .all(|button| button.keyEquivalent().to_string() != "\u{1b}"),
            "no button holds Escape, so without a watcher Escape closes nothing"
        );

        // Cancel is made a button that stays in when pressed, so a press
        // can be seen; this test never shows the warning.
        cancel.setButtonType(NSButtonType::PushOnPushOff);

        // Without the watcher, as before wish 176, Escape presses nothing.
        assert!(!presses_cancel(&app, &cancel, ESCAPE, "\u{1b}"));
        {
            let _escape = EscapeCancels::new(&cancel);
            assert!(
                presses_cancel(&app, &cancel, ESCAPE, "\u{1b}"),
                "while the warning is up, Escape presses Cancel"
            );
            assert!(
                !presses_cancel(&app, &cancel, A_KEY, "a"),
                "other keys don't"
            );
        }
        assert!(
            !presses_cancel(&app, &cancel, ESCAPE, "\u{1b}"),
            "once the warning is gone, Escape is the app's again"
        );
        println!("clear_recents_escape: ok");
    }

    /// Gives the app a key press as AppKit does, from its queue: true
    /// when that pressed `cancel`.
    fn presses_cancel(app: &NSApplication, cancel: &NSButton, code: u16, characters: &str) -> bool {
        let characters = NSString::from_str(characters);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            &characters,
            &characters,
            false,
            code,
        )
        .expect("a key press");
        app.postEvent_atStart(&event, true);
        let mode = NSString::from_str("kCFRunLoopDefaultMode");
        let taken =
            app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, None, &mode, true);
        let taken = taken.expect("the key press is in the queue");
        assert_eq!(taken.keyCode(), code);
        let before = cancel.state();
        app.sendEvent(&taken);
        cancel.state() != before
    }
}
