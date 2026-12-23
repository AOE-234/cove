//! Web requests through WinHTTP, Windows' own client: its certificates,
//! proxy settings and TLS. Answers arrive on Windows' threads, piece by
//! piece, as [`Event`]s.

use std::ffi::c_void;
use std::time::Duration;

use windows::Win32::Networking::WinHttp::*;
use windows::core::{PCWSTR, w};

use crate::Wide;

pub enum Event {
    /// The status, and where a redirect points.
    Status(u16, Option<String>),
    Bytes(Vec<u8>),
    End,
    Failed,
}

/// The settings every request of a chat shares. Nothing is stored: no
/// cookies, no cache, no saved sign-ins.
pub struct Session(Handle);

struct Handle(*mut c_void);

// SAFETY: WinHTTP's handles may be used from any thread.
unsafe impl Send for Handle {}
// SAFETY: as above.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed once, here.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn opened(handle: *mut c_void) -> Option<Handle> {
    (!handle.is_null()).then_some(Handle(handle))
}

/// A running request. Dropping it stops the answer.
pub struct Call {
    // The request closes before the connection it came from.
    _request: Handle,
    _connection: Handle,
}

/// What Windows' threads need while the request lives. Windows holds the
/// box and gives it back with the request's last message.
struct Context {
    events: Box<dyn Fn(Event) + Send>,
    /// Kept until the request has sent it.
    _body: Vec<u8>,
    piece: Vec<u8>,
}

const PIECE: usize = 16 * 1024;

impl Session {
    pub fn new() -> Option<Self> {
        // SAFETY: plain constants; the handle is checked.
        let session = opened(unsafe {
            WinHttpOpen(
                w!("Cove"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                WINHTTP_FLAG_ASYNC,
            )
        })?;
        // HTTP/2, and the older kind of address after 300 ms without an
        // answer from the newer one: a server on this PC often has only the
        // older. Windows too old for either goes on without it.
        for (option, value) in [
            (
                WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
                WINHTTP_PROTOCOL_FLAG_HTTP2,
            ),
            (WINHTTP_OPTION_IPV6_FAST_FALLBACK, 1),
        ] {
            // SAFETY: both options are numbers of this size.
            let _ =
                unsafe { WinHttpSetOption(Some(session.0), option, Some(&value.to_ne_bytes())) };
        }
        Some(Self(session))
    }

    /// Starts a request; `events` hears what comes back. The body makes it
    /// a POST. Redirects are only reported. Nothing when the address cannot
    /// be used.
    pub fn start(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
        timeout: Duration,
        events: impl Fn(Event) + Send + 'static,
    ) -> Option<Call> {
        let url = Wide::new(url);
        let mut parts = URL_COMPONENTS {
            dwStructSize: size_of::<URL_COMPONENTS>() as u32,
            dwHostNameLength: u32::MAX,
            dwUrlPathLength: u32::MAX,
            dwExtraInfoLength: u32::MAX,
            ..Default::default()
        };
        // SAFETY: the parts point into `url`, which outlives their use.
        let (host, path) = unsafe {
            WinHttpCrackUrl(url.units(), 0, &raw mut parts).ok()?;
            let text = |start: windows::core::PWSTR, length: u32| {
                (!start.is_null() && length > 0)
                    .then(|| std::slice::from_raw_parts(start.0, length as usize))
            };
            // The path runs on into the query. A fragment never leaves here.
            let whole = text(
                parts.lpszUrlPath,
                parts.dwUrlPathLength + parts.dwExtraInfoLength,
            )
            .unwrap_or_default();
            let end = whole.iter().position(|&unit| unit == u16::from(b'#'));
            (
                Wide::from_units(text(parts.lpszHostName, parts.dwHostNameLength)?),
                Wide::from_units(&whole[..end.unwrap_or(whole.len())]),
            )
        };
        let secure = match parts.nScheme {
            WINHTTP_INTERNET_SCHEME_HTTPS => WINHTTP_FLAG_SECURE,
            WINHTTP_INTERNET_SCHEME_HTTP => WINHTTP_OPEN_REQUEST_FLAGS(0),
            _ => return None,
        };
        let length = body.as_ref().map_or(0, Vec::len);
        let context = Box::new(Context {
            events: Box::new(events),
            _body: body.unwrap_or_default(),
            piece: vec![0; PIECE],
        });
        let sent = (length > 0).then(|| context._body.as_ptr().cast::<c_void>());
        let length = u32::try_from(length).ok()?;
        // SAFETY: every pointer is alive through its call; the body lives in
        // the context, which Windows gives back when the request closes.
        unsafe {
            let connection = opened(WinHttpConnect(self.0.0, host.as_ptr(), parts.nPort, 0))?;
            let request = opened(WinHttpOpenRequest(
                connection.0,
                if sent.is_some() {
                    w!("POST")
                } else {
                    w!("GET")
                },
                path.as_ptr(),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                secure,
            ))?;
            let off = WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_AUTHENTICATION;
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&off.to_ne_bytes()),
            )
            .ok()?;
            let wait = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
            WinHttpSetTimeouts(request.0, wait, wait, wait, wait).ok()?;
            for (name, value) in headers {
                let line: Vec<u16> = format!("{name}: {value}").encode_utf16().collect();
                WinHttpAddRequestHeaders(
                    request.0,
                    &line,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                )
                .ok()?;
            }
            // From here the handle's last message frees the context.
            let context = Box::into_raw(context);
            let given = WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_CONTEXT_VALUE,
                Some(&(context as usize).to_ne_bytes()),
            );
            let watched = WinHttpSetStatusCallback(
                request.0,
                Some(heard),
                WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS,
                0,
            );
            if given.is_err() || watched.is_some_and(|f| f as usize == usize::MAX) {
                drop(Box::from_raw(context));
                return None;
            }
            let call = Call {
                _request: request,
                _connection: connection,
            };
            if WinHttpSendRequest(
                call._request.0,
                None,
                sent,
                length,
                length,
                context as usize,
            )
            .is_err()
            {
                ((*context).events)(Event::Failed);
            }
            Some(call)
        }
    }
}

/// Windows calls this on its own threads, one message at a time.
unsafe extern "system" fn heard(
    request: *mut c_void,
    context: usize,
    message: u32,
    details: *mut c_void,
    length: u32,
) {
    let context = context as *mut Context;
    if context.is_null() {
        return;
    }
    // SAFETY: the context lives until the closing message below, the
    // request's last. `details` is as each message documents it.
    unsafe {
        let tell = move |event| ((*context).events)(event);
        // Asked to read, Windows waits until the piece is full. An answer
        // that comes word by word is asked about first.
        let ask = || WinHttpQueryDataAvailable(request, std::ptr::null_mut()).is_ok();
        let going = match message {
            WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => {
                WinHttpReceiveResponse(request, std::ptr::null_mut()).is_ok()
            }
            WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => match status(request) {
                Some(status) => {
                    tell(Event::Status(status, location(request)));
                    ask()
                }
                None => false,
            },
            WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE => match details.cast::<u32>().read() {
                0 => {
                    tell(Event::End);
                    true
                }
                waiting => WinHttpReadData(
                    request,
                    (*context).piece.as_mut_ptr().cast(),
                    waiting.min(PIECE as u32),
                    std::ptr::null_mut(),
                )
                .is_ok(),
            },
            WINHTTP_CALLBACK_STATUS_READ_COMPLETE => {
                let bytes = std::slice::from_raw_parts(details.cast::<u8>(), length as usize);
                tell(Event::Bytes(bytes.to_vec()));
                ask()
            }
            WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => false,
            WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => {
                drop(Box::from_raw(context));
                return;
            }
            _ => return,
        };
        if !going {
            tell(Event::Failed);
        }
    }
}

unsafe fn status(request: *mut c_void) -> Option<u16> {
    let mut code = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the flag asks for a number, and that is what is given room.
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut code).cast()),
            &raw mut size,
            std::ptr::null_mut(),
        )
    }
    .ok()?;
    u16::try_from(code).ok()
}

unsafe fn location(request: *mut c_void) -> Option<String> {
    // GitHub sends whoever downloads on to an address of over a thousand
    // letters, and one that did not fit would stop every update.
    let mut text = vec![0u16; 1 << 14];
    let mut size = size_of_val(text.as_slice()) as u32;
    // SAFETY: the buffer has the size given, in bytes.
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(text.as_mut_ptr().cast()),
            &raw mut size,
            std::ptr::null_mut(),
        )
    }
    .ok()?;
    String::from_utf16(text.get(..size as usize / 2)?).ok()
}
