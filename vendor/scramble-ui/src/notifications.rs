//! Install one process-wide observer per preference. Only the main queue
//! touches TIS, AppKit or the subscriber lists, even during startup.
#![allow(
    unsafe_code,
    reason = "Calls macOS notification center C and Objective-C FFI to observe the keyboard and accent color"
)]

use block2::RcBlock;
use dispatch2::DispatchQueue;
use iced::futures::channel::{
    mpsc::{self, UnboundedReceiver, UnboundedSender},
    oneshot,
};
use objc2_foundation::{NSNotificationCenter, NSOperationQueue, ns_string};
use std::{
    cell::RefCell,
    ffi::{c_int, c_void},
    ptr,
    sync::Once,
};

type Raw = *const c_void;
type Callback = extern "C" fn(Raw, Raw, Raw, Raw, Raw);
unsafe extern "C" {
    fn pthread_main_np() -> c_int;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFNotificationCenterGetDistributedCenter() -> Raw;
    fn CFNotificationCenterAddObserver(
        center: Raw,
        observer: Raw,
        callback: Callback,
        name: Raw,
        object: Raw,
        suspension: isize,
    );
}
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISNotifySelectedKeyboardInputSourceChanged: Raw;
}

type Accent = Option<(u8, u8, u8)>;
type List<T> = RefCell<Vec<(UnboundedSender<T>, Option<T>)>>;
thread_local! {
    static KEYBOARD: List<Option<bool>> = const { RefCell::new(Vec::new()) };
    static ACCENT: List<Accent> = const { RefCell::new(Vec::new()) };
}

fn publish<T: Copy + Eq>(list: &List<T>, value: T) {
    list.borrow_mut().retain_mut(|(sender, last)| {
        if sender.is_closed() {
            return false;
        }
        if *last == Some(value) {
            return true;
        }
        *last = Some(value);
        sender.unbounded_send(value).is_ok()
    });
}

fn refresh_keyboard() {
    let value = crate::input::keyboard_right_to_left();
    KEYBOARD.with(|list| publish(list, value));
}

fn refresh_accent() {
    let value = crate::desktop::read_accent();
    ACCENT.with(|list| publish(list, value));
}

extern "C" fn keyboard_changed(_: Raw, _: Raw, _: Raw, _: Raw, _: Raw) {
    DispatchQueue::main().exec_async(refresh_keyboard);
}

extern "C" fn accent_changed(_: Raw, _: Raw, _: Raw, _: Raw, _: Raw) {
    DispatchQueue::main().exec_async(refresh_accent);
}

pub fn keyboard() -> UnboundedReceiver<Option<bool>> {
    let (tx, rx) = mpsc::unbounded();
    DispatchQueue::main().exec_async(move || {
        static REGISTER: Once = Once::new();
        // SAFETY: the observer identity, Carbon name and callback are static.
        REGISTER.call_once(|| unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetDistributedCenter(),
                (&raw const REGISTER).cast(),
                keyboard_changed,
                kTISNotifySelectedKeyboardInputSourceChanged,
                ptr::null(),
                4,
            );
        });
        KEYBOARD.with_borrow_mut(|list| list.push((tx, None)));
        refresh_keyboard();
    });
    rx
}

pub fn accent() -> UnboundedReceiver<Accent> {
    let (tx, rx) = mpsc::unbounded();
    DispatchQueue::main().exec_async(move || {
        static REGISTER: Once = Once::new();
        // SAFETY: static observer and toll-free bridged NSString. The local
        // center retains its observer and block for the application's lifetime.
        REGISTER.call_once(|| unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetDistributedCenter(),
                (&raw const REGISTER).cast(),
                accent_changed,
                ptr::from_ref(ns_string!("AppleColorPreferencesChangedNotification")).cast(),
                ptr::null(),
                4,
            );
            let block = RcBlock::new(|_| refresh_accent());
            let _observer = NSNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(objc2_app_kit::NSSystemColorsDidChangeNotification),
                    None,
                    Some(&NSOperationQueue::mainQueue()),
                    &block,
                );
        });
        ACCENT.with_borrow_mut(|list| list.push((tx, None)));
        refresh_accent();
    });
    rx
}

pub(crate) async fn read_accent_now() -> Accent {
    // SAFETY: `pthread_main_np` is thread-safe and returns non-zero only on the main thread.
    if unsafe { pthread_main_np() } != 0 {
        return crate::desktop::read_accent();
    }
    let (tx, rx) = oneshot::channel();
    DispatchQueue::main().exec_async(move || {
        let _ = tx.send(crate::desktop::read_accent());
    });
    rx.await.ok().flatten()
}
