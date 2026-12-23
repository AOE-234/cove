//! Questions Windows asks in a box of its own, in front of a window.

use crate::Wide;
use std::os::windows::io::AsRawHandle;
use windows::Win32::Foundation::{HANDLE, HWND, S_OK};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_WARNING_ICON,
    TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW, TDF_SIZE_TO_CONTENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IDCANCEL, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL, MSG,
    MessageBoxW, MsgWaitForMultipleObjects, PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW,
    QS_SENDMESSAGE,
};
use windows::core::{BOOL, HRESULT, PCWSTR, s, w};

/// A question with buttons named for what they do.
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub title: String,
    pub body: String,
    /// From left to right. Escape and the close button answer with the
    /// last one when `cancels`.
    pub buttons: Vec<String>,
    /// The one Return presses.
    pub default: usize,
    /// Whether the last button does nothing.
    pub cancels: bool,
    /// A box to tick below, such as "Don't ask again".
    pub tick: Option<String>,
    pub warning: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub button: usize,
    pub ticked: bool,
}

type TaskDialogIndirect =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// Asks, and waits for the answer. `window` stays behind the box and takes
/// no clicks; with none, the box stands alone. `None` when it could not be
/// asked at all.
pub fn ask(window: Option<usize>, question: &Question) -> Option<Answer> {
    if cfg!(feature = "unattended") {
        return None;
    }
    // SAFETY: reads whose window it is.
    let mine = window.is_some_and(|window| unsafe {
        GetWindowThreadProcessId(HWND(window as *mut _), None) == GetCurrentThreadId()
    });
    if !mine {
        return show(window, question);
    }
    // Asked from inside the app's own event handling, no window can be drawn
    // until this returns. A box run here would ask them to draw without end;
    // on a thread of its own it cannot, and this one only waits.
    let question = question.clone();
    let asking = std::thread::spawn(move || show(window, &question));
    let handle = HANDLE(asking.as_raw_handle());
    // SAFETY: the thread's handle is held through the wait. The box sends its
    // owner a few messages, which must be heard; the rest stay in the queue.
    unsafe {
        while MsgWaitForMultipleObjects(Some(&[handle]), false, 500, QS_SENDMESSAGE).0 != 0 {
            let mut message = MSG::default();
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
        }
    }
    asking.join().ok().flatten()
}

fn show(window: Option<usize>, question: &Question) -> Option<Answer> {
    let owner = HWND(window.unwrap_or_default() as *mut _);
    let title = Wide::new(&question.title);
    let body = Wide::new(&question.body);
    let tick = question.tick.as_ref().map(Wide::new);
    let names: Vec<Wide> = question.buttons.iter().map(Wide::new).collect();
    let last = names.len().checked_sub(1)?;
    // Windows takes Escape as Cancel's number, 2; the rest start at 100.
    let number = |at: usize| {
        if at == last && question.cancels {
            IDCANCEL.0
        } else {
            100 + at as i32
        }
    };
    let buttons: Vec<TASKDIALOG_BUTTON> = names
        .iter()
        .enumerate()
        .map(|(at, name)| TASKDIALOG_BUTTON {
            nButtonID: number(at),
            pszButtonText: name.as_ptr(),
        })
        .collect();
    let mut flags = TDF_POSITION_RELATIVE_TO_WINDOW | TDF_SIZE_TO_CONTENT;
    if question.cancels {
        flags |= TDF_ALLOW_DIALOG_CANCELLATION;
    }
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: flags,
        pszWindowTitle: w!("Cove"),
        pszMainInstruction: title.as_ptr(),
        pszContent: body.as_ptr(),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: if question.warning {
                TD_WARNING_ICON
            } else {
                PCWSTR::null()
            },
        },
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: number(question.default),
        pszVerificationText: tick.as_ref().map_or(PCWSTR::null(), Wide::as_ptr),
        ..Default::default()
    };
    let (mut pressed, mut ticked) = (0, BOOL(0));
    // SAFETY: everything the box reads lives through the call. The call is
    // looked up by name because a program without a manifest gets an older
    // library that lacks it, and would otherwise not start.
    let shown = unsafe {
        LoadLibraryW(w!("comctl32.dll"))
            .ok()
            .and_then(|library| GetProcAddress(library, s!("TaskDialogIndirect")))
            .is_some_and(|call| {
                let call: TaskDialogIndirect = std::mem::transmute(call);
                call(&config, &mut pressed, std::ptr::null_mut(), &mut ticked) == S_OK
            })
    };
    if !shown {
        return plain(owner, question, &title, &body);
    }
    let button = (0..names.len()).find(|at| number(*at) == pressed)?;
    Some(Answer {
        button,
        ticked: ticked.as_bool(),
    })
}

/// The same question in the box every Windows has, for two buttons or
/// fewer.
fn plain(owner: HWND, question: &Question, title: &Wide, body: &Wide) -> Option<Answer> {
    let style = if question.buttons.len() > 1 {
        MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2
    } else {
        MB_ICONWARNING
    };
    // SAFETY: the words live through the call.
    let pressed = unsafe { MessageBoxW(Some(owner), body.as_ptr(), title.as_ptr(), style) };
    if pressed.0 == 0 {
        return None;
    }
    let button = if pressed == IDCANCEL {
        question.buttons.len() - 1
    } else {
        0
    };
    Some(Answer {
        button,
        ticked: false,
    })
}
