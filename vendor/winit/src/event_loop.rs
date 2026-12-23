//! Waits for Windows' messages and passes them on.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use std::{mem, panic, ptr};

use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle};
use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
    TIMER_ALL_ACCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetWindowLongPtrW, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT, RegisterClassExW, SetWindowLongPtrW,
    TranslateMessage, WM_USER, WNDCLASSEXW,
};

use crate::event::Event;
use crate::runner::Runner;
use crate::window::{Theme, Window, WindowAttributes};
use crate::{theme, wide};

/// How long the loop waits when Windows has nothing to tell.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ControlFlow {
    #[default]
    Wait,
    WaitUntil(Instant),
}

pub struct EventLoop<T: 'static> {
    sender: Sender<T>,
    receiver: Receiver<T>,
    target: Target,
    active: ActiveEventLoop,
}

/// The loop, as the application sees it while it runs.
#[derive(Clone)]
pub struct ActiveEventLoop {
    pub(crate) runner: Rc<Runner>,
}

impl<T: 'static> EventLoop<T> {
    pub fn new() -> Self {
        let runner = Rc::new(Runner::default());
        let (sender, receiver) = mpsc::channel();
        Self {
            sender,
            receiver,
            target: Target::new(&runner),
            active: ActiveEventLoop { runner },
        }
    }

    pub fn create_proxy(&self) -> EventLoopProxy<T> {
        EventLoopProxy {
            target: self.target.0,
            sender: self.sender.clone(),
        }
    }

    pub fn owned_display_handle(&self) -> OwnedDisplayHandle {
        OwnedDisplayHandle
    }

    /// Whether Windows is set to light or dark.
    pub fn system_theme(&self) -> Theme {
        theme::system()
    }

    /// Runs until [`ActiveEventLoop::exit`].
    pub fn run(self, mut handler: impl FnMut(Event<T>, &ActiveEventLoop) + 'static) {
        let Self {
            receiver,
            target,
            active,
            ..
        } = self;
        let runner = active.runner.clone();
        runner.set_handler(Some(Box::new(move |event| {
            let event = match event {
                Event::TimeReached => Event::TimeReached,
                Event::WindowEvent { window_id, event } => Event::WindowEvent { window_id, event },
                Event::AboutToWait => Event::AboutToWait,
                // One was sent before each message that says so.
                Event::UserEvent(()) => match receiver.try_recv() {
                    Ok(event) => Event::UserEvent(event),
                    Err(_) => return,
                },
            };
            handler(event, &active);
        })));

        let timer = Timer::new();
        loop {
            runner.send(Event::AboutToWait);
            if runner.is_over() {
                break;
            }
            let until = runner.control_flow.get();
            wait(&timer, until);
            if matches!(until, ControlFlow::WaitUntil(time) if time <= Instant::now()) {
                runner.send(Event::TimeReached);
            }
            runner.send_waiting();
            dispatch(&runner);
            if runner.is_over() {
                break;
            }
        }
        // It holds the runner that holds it.
        runner.set_handler(None);
        drop(target);
        if let Some(panic) = runner.take_panic() {
            panic::resume_unwind(panic);
        }
    }
}

impl<T: 'static> Default for EventLoop<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl ActiveEventLoop {
    pub fn create_window(&self, attributes: &WindowAttributes) -> std::io::Result<Window> {
        Window::new(&self.runner, attributes)
    }

    pub fn control_flow(&self) -> ControlFlow {
        self.runner.control_flow.get()
    }

    pub fn set_control_flow(&self, control_flow: ControlFlow) {
        self.runner.control_flow.set(control_flow);
    }

    pub fn exit(&self) {
        self.runner.exiting.set(true);
    }

    pub fn exiting(&self) -> bool {
        self.runner.exiting.get()
    }
}

/// Passes on every message there is, or those up to the drawing of a window:
/// what the application gathered until then is handled before the next.
fn dispatch(runner: &Runner) {
    runner.drew.set(false);
    // SAFETY: a record of numbers, which may all be zero. Windows fills it in
    // and reads it back.
    unsafe {
        let mut message: MSG = mem::zeroed();
        while !runner.drew.get()
            && !runner.is_over()
            && PeekMessageW(&mut message, 0, 0, 0, PM_REMOVE) != 0
        {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Waits until there is a message, or until the time asked for.
fn wait(timer: &Timer, until: ControlFlow) {
    let left = match until {
        ControlFlow::Wait => None,
        ControlFlow::WaitUntil(time) => match time.saturating_duration_since(Instant::now()) {
            Duration::ZERO => return,
            left => Some(left),
        },
    };
    let timer = left.and_then(|left| timer.set(left));
    let handles = [timer.unwrap_or_default()];
    // Whole milliseconds, for a PC without such a timer.
    let limit = left.map_or(INFINITE, |left| {
        u32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(INFINITE)
    });
    // SAFETY: as many handles as said, live for the call.
    unsafe {
        MsgWaitForMultipleObjectsEx(
            u32::from(timer.is_some()),
            handles.as_ptr(),
            limit,
            // Screen readers' questions wake it too.
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        );
    }
}

/// Windows counts whole ticks of up to 16 ms where a wait is given in
/// milliseconds. This timer is exact to about half of one.
struct Timer(Option<OwnedHandle>);

impl Timer {
    fn new() -> Self {
        // SAFETY: a new handle, owned here.
        Self(unsafe {
            let handle = CreateWaitableTimerExW(
                ptr::null(),
                ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            );
            (handle != 0).then(|| OwnedHandle::from_raw_handle(handle as _))
        })
    }

    /// Starts it, and gives the handle that tells when `left` is over.
    fn set(&self, left: Duration) -> Option<HANDLE> {
        let handle = self.0.as_ref()?.as_raw_handle() as HANDLE;
        // In steps of 100 ns, below zero for a time from now.
        let due = -i64::try_from(left.as_nanos().div_ceil(100)).ok()?;
        // SAFETY: a live handle, and a number to read.
        (unsafe { SetWaitableTimer(handle, &due, 0, None, ptr::null(), 0) } != 0).then_some(handle)
    }
}

/// Sends the application events from any thread.
#[derive(Debug)]
pub struct EventLoopProxy<T: 'static> {
    target: HWND,
    sender: Sender<T>,
}

impl<T: 'static> Clone for EventLoopProxy<T> {
    fn clone(&self) -> Self {
        Self {
            target: self.target,
            sender: self.sender.clone(),
        }
    }
}

impl<T: 'static> EventLoopProxy<T> {
    /// Does nothing once the loop has ended.
    pub fn send_event(&self, event: T) {
        if self.sender.send(event).is_ok() {
            // SAFETY: a number for a window, which may be gone.
            unsafe { PostMessageW(self.target, SENT, 0, 0) };
        }
    }
}

/// There is one desktop to draw on.
#[derive(Clone, Copy)]
pub struct OwnedDisplayHandle;

impl HasDisplayHandle for OwnedDisplayHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// Tells [`Target`] that a proxy sent something.
const SENT: u32 = WM_USER;

/// A window that is never shown and only takes messages, so that what the
/// proxies send arrives while a menu, a box or the move of a window has
/// Windows wait for messages in a loop of its own.
struct Target(HWND);

impl Target {
    fn new(runner: &Rc<Runner>) -> Self {
        let class = wide("Cove messages");
        // SAFETY: the class and its name live through both calls. The window
        // holds the runner for as long as it lives; see `procedure`.
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..mem::zeroed()
            });
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                0,
                instance,
                ptr::null(),
            );
            assert_ne!(window, 0, "no window: {}", std::io::Error::last_os_error());
            SetWindowLongPtrW(window, GWLP_USERDATA, Rc::into_raw(runner.clone()) as isize);
            Self(window)
        }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: the window was made on this thread, and what `new` left in
        // it is taken back once.
        unsafe {
            let runner = SetWindowLongPtrW(self.0, GWLP_USERDATA, 0) as *const Runner;
            DestroyWindow(self.0);
            drop(Rc::from_raw(runner));
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the window's own number, which is a live runner or zero.
    unsafe {
        let runner = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Runner;
        if message == SENT
            && let Some(runner) = runner.as_ref()
        {
            runner.send(Event::UserEvent(()));
            return 0;
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_runs_until_told_to_stop_and_keeps_the_order() {
        let events = EventLoop::<u32>::new();
        let proxy = events.create_proxy();
        for number in 0..3 {
            proxy.send_event(number);
        }
        let other = proxy.clone();
        let sent = std::thread::spawn(move || other.send_event(3));
        sent.join().unwrap();
        let (told, heard) = mpsc::channel();
        events.run(move |event, active| match event {
            Event::UserEvent(number) => {
                told.send(number).unwrap();
                if number == 3 {
                    active.exit();
                }
            }
            Event::AboutToWait => {}
            other => panic!("{other:?}"),
        });
        assert_eq!(heard.iter().collect::<Vec<_>>(), [0, 1, 2, 3]);
        // The loop is over; nobody is there to hear it.
        proxy.send_event(4);
    }

    #[test]
    fn it_wakes_at_the_time_asked_for() {
        let began = Instant::now();
        let until = began + Duration::from_millis(30);
        let (told, heard) = mpsc::channel();
        EventLoop::<()>::new().run(move |event, active| match event {
            Event::AboutToWait => active.set_control_flow(ControlFlow::WaitUntil(until)),
            Event::TimeReached => {
                told.send(Instant::now()).unwrap();
                active.exit();
            }
            other => panic!("{other:?}"),
        });
        let late = heard.recv().unwrap().saturating_duration_since(until);
        assert!(began.elapsed() >= Duration::from_millis(30));
        assert!(late < Duration::from_millis(200), "{late:?} late");
    }
}
