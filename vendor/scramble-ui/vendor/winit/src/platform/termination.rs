//! Handle macOS application termination requests asynchronously.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::OnceLock;

use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::MainThreadMarker;

type Handler = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Termination {
    handler: OnceLock<Handler>,
    pending: AtomicBool,
    reply_queued: AtomicBool,
}

static TERMINATION: Termination = Termination {
    handler: OnceLock::new(),
    pending: AtomicBool::new(false),
    reply_queued: AtomicBool::new(false),
};

/// Installs the process's termination handler. The handler must post a
/// message to the application so it can finish its work and call [`reply`].
/// AppKit calls the handler on the main thread. Install it only once.
pub fn set_handler(handler: impl Fn() + Send + Sync + 'static) {
    assert!(TERMINATION.handler.set(Box::new(handler)).is_ok());
}

/// Whether AppKit is waiting for the application's answer.
pub fn is_pending() -> bool {
    TERMINATION.pending.load(Relaxed)
}

pub(crate) fn requested() -> NSApplicationTerminateReply {
    TERMINATION.requested()
}

/// Answers a pending termination request on the main thread. Extra replies
/// for the same request are ignored. Call this in place of exiting the
/// event loop when AppKit initiated the quit.
pub fn reply(should_terminate: bool) {
    let mtm = MainThreadMarker::new().expect("reply to AppKit on the main thread");
    if TERMINATION.queue_reply() {
        // AppKit can synchronously emit applicationWillTerminate: on yes.
        // Send the answer after winit's non-reentrant event handler returns.
        crate::platform_impl::queue_termination_reply(mtm, move || {
            TERMINATION.send_reply(|| {
                // SAFETY: AppKit requested this answer and it is sent on the main thread.
                unsafe {
                    NSApplication::sharedApplication(mtm)
                        .replyToApplicationShouldTerminate(should_terminate);
                }
            });
        });
    }
}

impl Termination {
    fn requested(&self) -> NSApplicationTerminateReply {
        if let Some(handler) = self.handler.get() {
            if !self.pending.swap(true, Relaxed) {
                handler();
            }
            NSApplicationTerminateReply::NSTerminateLater
        } else {
            NSApplicationTerminateReply::NSTerminateNow
        }
    }

    fn queue_reply(&self) -> bool {
        self.pending.load(Relaxed) && !self.reply_queued.swap(true, Relaxed)
    }

    fn send_reply(&self, send: impl FnOnce()) {
        self.reply_queued.store(false, Relaxed);
        if self.pending.swap(false, Relaxed) {
            send();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicUsize, Arc};

    #[test]
    fn appkit_waits_for_one_answer_per_request_only_with_hook() {
        let termination = Termination::default();
        assert_eq!(termination.requested().0, 1);
        assert!(!termination.queue_reply());

        let calls = Arc::new(AtomicUsize::new(0));
        let callback_calls = calls.clone();
        assert!(termination
            .handler
            .set(Box::new(move || {
                callback_calls.fetch_add(1, Relaxed);
            }))
            .is_ok());
        let mut answers = Vec::new();
        for answer in [false, true] {
            assert_eq!(termination.requested().0, 2);
            assert_eq!(termination.requested().0, 2);
            assert_eq!(calls.load(Relaxed), answers.len() + 1);
            assert!(termination.queue_reply());
            assert!(!termination.queue_reply());
            assert_eq!(termination.requested().0, 2);
            assert_eq!(calls.load(Relaxed), answers.len() + 1);
            termination.send_reply(|| answers.push(answer));
            assert!(!termination.queue_reply());
            termination.send_reply(|| panic!("duplicate reply"));
        }
        assert_eq!(answers, [false, true]);
    }
}
