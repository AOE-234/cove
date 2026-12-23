//! Hands events to the application one at a time.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic;

use crate::event::{Event, WindowEvent};
use crate::event_loop::ControlFlow;

type Handler = Box<dyn FnMut(Event<()>)>;

/// Windows calls a window's procedure again from within many of the calls the
/// application makes while it handles an event. What is told meanwhile waits
/// here until it is done.
#[derive(Default)]
pub(crate) struct Runner {
    /// Taken out while it runs.
    handler: Cell<Option<Handler>>,
    waiting: RefCell<VecDeque<Event<()>>>,
    pub control_flow: Cell<ControlFlow>,
    pub exiting: Cell<bool>,
    /// Whether a window was drawn since this was last cleared.
    pub drew: Cell<bool>,
    panic: Cell<Option<Box<dyn Any + Send>>>,
}

impl Runner {
    pub fn set_handler(&self, handler: Option<Handler>) {
        self.handler.set(handler);
    }

    /// Whether the application is handling an event now.
    pub fn is_busy(&self) -> bool {
        let handler = self.handler.take();
        let busy = handler.is_none();
        self.handler.set(handler);
        busy
    }

    pub fn send(&self, event: Event<()>) {
        if matches!(
            event,
            Event::WindowEvent {
                event: WindowEvent::RedrawRequested,
                ..
            }
        ) {
            self.call(event);
            self.drew.set(true);
        } else if self.is_busy() {
            self.waiting.borrow_mut().push_back(event);
        } else {
            self.call(event);
            self.send_waiting();
        }
    }

    pub fn send_waiting(&self) {
        loop {
            // The queue is let go of before the event is handled, which may
            // add to it.
            let Some(event) = self.waiting.borrow_mut().pop_front() else {
                return;
            };
            self.call(event);
        }
    }

    fn call(&self, event: Event<()>) {
        self.catch(|| {
            let mut handler = self
                .handler
                .take()
                .expect("an event was handled within another");
            handler(event);
            self.handler.set(Some(handler));
        });
    }

    /// Runs `work`, keeping a panic for [`take_panic`](Self::take_panic): one
    /// may not pass through Windows' own code, which called this. Nothing
    /// runs after a panic.
    pub fn catch<R>(&self, work: impl FnOnce() -> R) -> Option<R> {
        let earlier = self.panic.take();
        if earlier.is_some() {
            self.panic.set(earlier);
            return None;
        }
        let result = panic::catch_unwind(panic::AssertUnwindSafe(work));
        // One from a call within this one came first.
        match (self.panic.take(), result) {
            (None, Ok(result)) => Some(result),
            (Some(panic), _) | (None, Err(panic)) => {
                self.panic.set(Some(panic));
                None
            }
        }
    }

    /// Whether the application asked to stop, or panicked.
    pub fn is_over(&self) -> bool {
        let panic = self.panic.take();
        let panicked = panic.is_some();
        self.panic.set(panic);
        panicked || self.exiting.get()
    }

    pub fn take_panic(&self) -> Option<Box<dyn Any + Send>> {
        self.panic.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn what_is_told_during_an_event_comes_after_it() {
        let runner = Rc::new(Runner::default());
        let told = Rc::new(RefCell::new(Vec::new()));
        let (inner, list) = (runner.clone(), told.clone());
        runner.set_handler(Some(Box::new(move |event| {
            list.borrow_mut().push(format!("{event:?} begins"));
            if event == Event::TimeReached {
                assert!(inner.is_busy());
                inner.send(Event::AboutToWait);
                inner.send(Event::UserEvent(()));
            }
            list.borrow_mut().push("ends".into());
        })));
        assert!(!runner.is_busy());
        runner.send(Event::TimeReached);
        let expected = [
            "TimeReached begins",
            "ends",
            "AboutToWait begins",
            "ends",
            "UserEvent(()) begins",
            "ends",
        ];
        assert_eq!(*told.borrow(), expected);
        runner.set_handler(None);
    }

    #[test]
    fn nothing_runs_after_a_panic() {
        let runner = Runner::default();
        assert_eq!(runner.catch(|| 1), Some(1));
        let inner = runner.catch(|| {
            let _ = runner.catch(|| panic!("first"));
            2
        });
        assert_eq!(inner, None);
        assert_eq!(runner.catch(|| 3), None);
        assert!(runner.is_over());
        let panic = runner.take_panic().unwrap();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"first"));
        assert_eq!(runner.catch(|| 4), Some(4));
    }
}
