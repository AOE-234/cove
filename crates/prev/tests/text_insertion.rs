//! Text macOS inserts arrives in Cove exactly once: typed, from the emoji
//! panel or dictation, composed, or picked as an accent. AppKit's own calls
//! are made on the view of a window that is never shown.
#![allow(unsafe_code, reason = "AppKit's text calls")]
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSNotFound, NSPoint, NSRange, NSString};
use std::ptr::null_mut;
use winit::application::ApplicationHandler;
use winit::event::{Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

const NOWHERE: NSRange = NSRange::new(NSNotFound as usize, 0);

/// What AppKit does to the view, and the text and keys Cove must then get.
type Step = (&'static str, fn(&View), &'static [&'static str]);

const STEPS: &[Step] = &[
    ("typing", |view| view.key("a"), &["key a"]),
    (
        "emoji panel",
        |view| view.insert("🎉", NOWHERE),
        &["text 🎉"],
    ),
    ("typing after it", |view| view.key("b"), &["key b"]),
    ("an empty insertion", |view| view.insert("", NOWHERE), &[]),
    (
        "a control character",
        |view| view.insert("\u{8}", NOWHERE),
        &[],
    ),
    (
        "dictation: composed, then inserted with no key",
        |view| {
            view.mark("word");
            view.insert("words", NOWHERE);
        },
        &["text words"],
    ),
    ("typing after it", |view| view.key("c"), &["key c"]),
    (
        "Pinyin: composed in steps, then chosen with the mouse",
        |view| {
            view.mark("n");
            view.mark("ni");
            view.insert("你", NOWHERE);
        },
        &["text 你"],
    ),
    (
        "a composition given up",
        |view| {
            view.mark("n");
            view.mark("");
        },
        &[],
    ),
    ("typing after it", |view| view.key("e"), &["key e"]),
    (
        "an accent picked for the letter held down",
        |view| view.insert("é", NSRange::new(0, 1)),
        &["key Backspace", "text é"],
    ),
    ("typing after it", |view| view.key("d"), &["key d"]),
];

struct View(*mut AnyObject);

impl View {
    fn of(window: &Window) -> Self {
        match window.window_handle().unwrap().as_raw() {
            RawWindowHandle::AppKit(handle) => Self(handle.ns_view.as_ptr().cast()),
            _ => unreachable!("a Mac window"),
        }
    }

    fn key(&self, character: &str) {
        let characters = NSString::from_str(character);
        unsafe {
            let window: *mut AnyObject = msg_send![self.0, window];
            let number: isize = msg_send![window, windowNumber];
            let event: Retained<AnyObject> = msg_send![
                class!(NSEvent),
                keyEventWithType: 10usize,
                location: NSPoint::new(0., 0.),
                modifierFlags: 0usize,
                timestamp: 0f64,
                windowNumber: number,
                context: null_mut::<AnyObject>(),
                characters: &*characters,
                charactersIgnoringModifiers: &*characters,
                isARepeat: false,
                keyCode: 0u16
            ];
            let _: () = msg_send![self.0, keyDown: &*event];
        }
    }

    fn insert(&self, text: &str, replacing: NSRange) {
        let text = NSString::from_str(text);
        unsafe { msg_send![self.0, insertText: &*text, replacementRange: replacing] }
    }

    fn mark(&self, text: &str) {
        let end = NSRange::new(text.encode_utf16().count(), 0);
        let text = NSString::from_str(text);
        unsafe {
            msg_send![self.0, setMarkedText: &*text, selectedRange: end, replacementRange: NOWHERE]
        }
    }
}

#[derive(Default)]
struct App {
    window: Option<Window>,
    turns: usize,
    got: Vec<String>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let hidden = Window::default_attributes()
            .with_visible(false)
            .with_active(false);
        let window = events.create_window(hidden).unwrap();
        window.set_ime_allowed(true);
        self.window = Some(window);
        events.set_control_flow(ControlFlow::Poll);
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::Ime(Ime::Commit(text)) => self.got.push(format!("text {text}")),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                let key = match &event.logical_key {
                    winit::keyboard::Key::Named(named) => format!("{named:?}"),
                    _ => event.text.unwrap_or_default().to_string(),
                };
                self.got.push(format!("key {key}"));
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        // Each step's events arrive over the next turns of the loop.
        let (step, rest) = (self.turns / 3, self.turns % 3);
        self.turns += 1;
        if rest == 0
            && let Some((_, act, _)) = STEPS.get(step)
        {
            self.got.clear();
            act(&View::of(self.window.as_ref().unwrap()));
        } else if rest == 2 {
            let Some((name, _, expected)) = STEPS.get(step) else {
                return events.exit();
            };
            assert_eq!(self.got, *expected, "{name}");
        }
    }
}

fn main() {
    prev_test_kit::on_main_thread(all);
}

fn all() {
    let events = EventLoop::builder()
        .with_activation_policy(ActivationPolicy::Prohibited)
        .with_activate_ignoring_other_apps(false)
        .build()
        .unwrap();
    let mut app = App::default();
    events.run_app(&mut app).unwrap();
    assert!(app.turns >= STEPS.len() * 3);
}
