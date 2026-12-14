//! Foundation owns the serial callback queue. Only owned bytes, headers and
//! error codes cross over to the conversation worker.
#![allow(unsafe_code)]

use crate::Problem;
use block2::DynBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableCopying, NSMutableURLRequest, NSOperationQueue,
    NSString, NSURL, NSURLRequest, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
    NSURLSessionDataDelegate, NSURLSessionDataTask, NSURLSessionDelegate,
    NSURLSessionResponseDisposition, NSURLSessionTask, NSURLSessionTaskDelegate,
};
use std::collections::HashMap;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

enum Packet {
    Response(u16, Vec<(String, String)>),
    Bytes(Vec<u8>),
    End(Option<(String, isize)>),
    Cancelled,
}

type Tasks = Mutex<HashMap<usize, mpsc::Sender<Packet>>>;

define_class!(
    // SAFETY: NSObject has no thread affinity. All state is synchronized,
    // contains no references back to the session, and owns its senders.
    #[unsafe(super(NSObject))]
    #[name = "PrevAssistantSessionDelegate"]
    #[ivars = Tasks]
    struct Delegate;
    // SAFETY: inherits NSObject's implementation.
    unsafe impl NSObjectProtocol for Delegate {}
    // SAFETY: only the optional methods below are implemented. No challenge
    // handler overrides Foundation's TLS trust decisions.
    unsafe impl NSURLSessionDelegate for Delegate {}
    // SAFETY: selectors and argument types match the generated protocol.
    unsafe impl NSURLSessionTaskDelegate for Delegate {
        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn complete(&self, _: &NSURLSession, task: &NSURLSessionTask, error: Option<&NSError>) {
            if let Some(tx) = self
                .ivars()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&task.taskIdentifier())
            {
                let _ = tx.send(Packet::End(
                    error.map(|e| (e.domain().to_string(), e.code())),
                ));
            }
        }

        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirect(
            &self,
            _: &NSURLSession,
            task: &NSURLSessionTask,
            _: &NSHTTPURLResponse,
            request: &NSURLRequest,
            finish: &DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            let original = task.originalRequest().and_then(|r| r.URL());
            let same = original.zip(request.URL()).is_some_and(|(a, b)| {
                a.scheme() == b.scheme() && a.host() == b.host() && a.port() == b.port()
            });
            let next = request.mutableCopy();
            if !same {
                for field in ["Authorization", "x-api-key", "x-goog-api-key"] {
                    next.setValue_forHTTPHeaderField(None, &NSString::from_str(field));
                }
                // A 307/308 must not forward a student's document to a new origin.
                if next.HTTPBody().is_some() || next.HTTPMethod().to_string() == "POST" {
                    finish.call((std::ptr::null_mut(),));
                    return;
                }
            }
            finish.call((Retained::as_ptr(&next).cast_mut().cast(),));
        }
    }

    // SAFETY: the block is invoked exactly once on the delegate queue.
    // No borrowed response, data or completion block escapes its callback.
    unsafe impl NSURLSessionDataDelegate for Delegate {
        #[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
        fn response(
            &self,
            _: &NSURLSession,
            task: &NSURLSessionDataTask,
            response: &NSURLResponse,
            finish: &DynBlock<dyn Fn(NSURLSessionResponseDisposition)>,
        ) {
            if let Some(http) = response.downcast_ref::<NSHTTPURLResponse>() {
                let (keys, values) = http.allHeaderFields().to_vecs();
                let fields = keys
                    .iter()
                    .zip(&values)
                    .filter_map(|(k, v)| {
                        Some((
                            k.downcast_ref::<NSString>()?.to_string(),
                            v.downcast_ref::<NSString>()?.to_string(),
                        ))
                    })
                    .collect();
                let status = u16::try_from(http.statusCode()).unwrap_or(0);
                self.send(task, Packet::Response(status, fields));
            }
            finish.call((NSURLSessionResponseDisposition::Allow,));
        }
        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn data(&self, _: &NSURLSession, task: &NSURLSessionDataTask, data: &NSData) {
            self.send(task, Packet::Bytes(data.to_vec()));
        }
    }
);

impl Delegate {
    fn send(&self, task: &NSURLSessionTask, packet: Packet) {
        if let Some(tx) = self
            .ivars()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&task.taskIdentifier())
        {
            let _ = tx.send(packet);
        }
    }
}

pub(super) struct Session {
    session: Retained<NSURLSession>,
    delegate: Retained<Delegate>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.session.invalidateAndCancel();
    }
}

#[derive(Default)]
pub(super) struct Control(Mutex<State>);
#[derive(Default)]
struct State {
    generation: u64,
    active: Option<(Retained<NSURLSessionDataTask>, mpsc::Sender<Packet>)>,
}

impl Control {
    pub fn generation(&self) -> u64 {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).generation
    }
    pub fn cancel(&self) {
        let active = {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            state.generation = state.generation.wrapping_add(1);
            state.active.take()
        };
        if let Some((task, tx)) = active {
            task.cancel();
            let _ = tx.send(Packet::Cancelled);
        }
    }
}

/// One worker issues at most one request at a time. Check the same generation
/// before resuming the native task, on each chunk, and before emitting events.
pub(super) struct Turn<'a> {
    pub control: &'a Control,
    pub generation: u64,
}
impl Turn<'_> {
    pub fn current(&self) -> bool {
        self.control.generation() == self.generation
    }
}

pub(super) struct Request<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'static str, String)],
    pub body: Option<&'a serde_json::Value>,
    pub timeout: Duration,
}

impl Session {
    pub fn new() -> Self {
        autoreleasepool(|_| {
            let allocated = Delegate::alloc().set_ivars(Tasks::default());
            // SAFETY: the allocated NSObject has initialized Rust ivars.
            let delegate: Retained<Delegate> = unsafe { msg_send![super(allocated), init] };
            let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
            config.setHTTPShouldSetCookies(false);
            config.setHTTPCookieStorage(None);
            config.setURLCache(None);
            config.setURLCredentialStorage(None);
            let queue = NSOperationQueue::new();
            queue.setMaxConcurrentOperationCount(1);
            // SAFETY: this private serial queue never runs UI work. The
            // delegate is Send + Sync and is retained until invalidation.
            let session = unsafe {
                NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
                    &config,
                    Some(ProtocolObject::from_ref(&*delegate)),
                    Some(&queue),
                )
            };
            Self { session, delegate }
        })
    }

    fn task(&self, req: &Request<'_>) -> Result<Retained<NSURLSessionDataTask>, Problem> {
        let url = NSURL::URLWithString(&NSString::from_str(req.url))
            .filter(|u| {
                u.host().is_some()
                    && u.scheme()
                        .is_some_and(|s| matches!(s.to_string().as_str(), "http" | "https"))
            })
            .ok_or(Problem::Unreachable)?;
        let request = NSMutableURLRequest::requestWithURL(&url);
        request.setTimeoutInterval(req.timeout.as_secs_f64());
        for (name, value) in req.headers {
            if value.contains(['\r', '\n', '\0']) {
                return Err(Problem::Key);
            }
            request.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(value)),
                &NSString::from_str(name),
            );
        }
        if let Some(body) = req.body {
            request.setHTTPMethod(&NSString::from_str("POST"));
            request.setValue_forHTTPHeaderField(
                Some(&NSString::from_str("application/json")),
                &NSString::from_str("Content-Type"),
            );
            request.setHTTPBody(Some(&NSData::with_bytes(body.to_string().as_bytes())));
        }
        Ok(self.session.dataTaskWithRequest(&request))
    }

    pub fn send(
        &self,
        req: Request<'_>,
        turn: &Turn<'_>,
        mut chunk: impl FnMut(&[u8]) -> Result<(), Problem>,
    ) -> Result<(), Problem> {
        let task = autoreleasepool(|_| self.task(&req))?;
        let (tx, rx) = mpsc::channel();
        {
            let mut state = turn.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if state.generation != turn.generation {
                task.cancel();
                return Err(cancelled());
            }
            self.delegate
                .ivars()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(task.taskIdentifier(), tx.clone());
            state.active = Some((task.clone(), tx));
            task.resume();
        }
        let result = receive(rx, turn, req.timeout, &mut chunk);
        turn.control
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .take();
        if result.is_err() {
            task.cancel();
        }
        result
    }
}

fn cancelled() -> Problem {
    Problem::Other("Request cancelled.".into())
}

fn receive(
    rx: mpsc::Receiver<Packet>,
    turn: &Turn<'_>,
    timeout: Duration,
    chunk: &mut impl FnMut(&[u8]) -> Result<(), Problem>,
) -> Result<(), Problem> {
    let started = Instant::now();
    let mut status = 0;
    let mut error = Vec::new();
    loop {
        // Discovery/listing use a wall-clock deadline, even with a trickling
        // body. Generation uses an idle timeout between deliveries.
        let wait = if timeout <= Duration::from_secs(10) {
            timeout
                .checked_sub(started.elapsed())
                .ok_or(Problem::Unreachable)?
        } else {
            timeout
        };
        let packet = rx.recv_timeout(wait).map_err(|_| Problem::Unreachable)?;
        if !turn.current() {
            return Err(cancelled());
        }
        match packet {
            Packet::Response(code, _headers) => status = code,
            Packet::Bytes(bytes) if (200..300).contains(&status) => chunk(&bytes)?,
            Packet::Bytes(bytes) => error.extend(
                bytes
                    .into_iter()
                    .take(65536usize.saturating_sub(error.len())),
            ),
            Packet::Cancelled => return Err(cancelled()),
            Packet::End(Some((domain, -999))) if domain == "NSURLErrorDomain" => {
                return Err(cancelled());
            }
            Packet::End(Some(_)) => return Err(Problem::Unreachable),
            Packet::End(None) if (200..300).contains(&status) => return Ok(()),
            Packet::End(None) if status == 0 => return Err(Problem::Unreachable),
            Packet::End(None) => {
                return Err(Problem::response(
                    Some(status),
                    &String::from_utf8_lossy(&error),
                    false,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::rc::Weak;

    #[test]
    fn invalidation_releases_the_native_delegate() {
        let weak = {
            let client = Session::new();
            let config = client.session.configuration();
            assert!(config.URLCache().is_none());
            assert!(config.URLCredentialStorage().is_none());
            assert!(config.HTTPCookieStorage().is_none());
            assert!(!config.HTTPShouldSetCookies());
            assert_eq!(
                client.session.delegateQueue().maxConcurrentOperationCount(),
                1
            );
            Weak::from_retained(&client.delegate)
        };
        let start = Instant::now();
        while weak.load().is_some() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "delegate retained after invalidation"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
