//! Windows' own web client owns the callback threads. Only owned bytes and
//! statuses cross over to the conversation worker.

use crate::Problem;
use prev_windows::http::{self, Event};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

enum Packet {
    Answer(Event),
    Cancelled,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) struct Session(Option<http::Session>);

#[derive(Default)]
pub(super) struct Control(Mutex<State>);

#[derive(Default)]
struct State {
    generation: u64,
    active: Option<mpsc::Sender<Packet>>,
}

impl Control {
    pub fn generation(&self) -> u64 {
        lock(&self.0).generation
    }

    /// The worker hears this at once and drops the request, which stops it.
    pub fn cancel(&self) {
        let mut state = lock(&self.0);
        state.generation = state.generation.wrapping_add(1);
        if let Some(tx) = state.active.take() {
            let _ = tx.send(Packet::Cancelled);
        }
    }
}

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

/// The scheme, host and port a key was given for.
fn origin(url: &str) -> &str {
    let host = url.find("://").map_or(0, |at| at + 3);
    let end = url[host..].find(['/', '?', '#']);
    &url[..end.map_or(url.len(), |at| host + at)]
}

fn cancelled() -> Problem {
    Problem::Other("Request cancelled.".into())
}

const MOST_REDIRECTS: usize = 5;

impl Session {
    pub fn new() -> Self {
        Self(http::Session::new())
    }

    pub fn send(
        &self,
        req: Request<'_>,
        turn: &Turn<'_>,
        mut chunk: impl FnMut(&[u8]) -> Result<(), Problem>,
    ) -> Result<(), Problem> {
        if req
            .headers
            .iter()
            .any(|(_, value)| value.contains(['\r', '\n', '\0']))
        {
            return Err(Problem::Key);
        }
        let session = self.0.as_ref().ok_or(Problem::Unreachable)?;
        let mut url = req.url.to_owned();
        for _ in 0..=MOST_REDIRECTS {
            // Another server gets neither the keys nor a student's document.
            let same = origin(&url).eq_ignore_ascii_case(origin(req.url));
            if !same && req.body.is_some() {
                return Err(Problem::Unreachable);
            }
            let mut headers: Vec<(&str, &str)> = Vec::new();
            if same {
                headers.extend(
                    req.headers
                        .iter()
                        .map(|(name, value)| (*name, value.as_str())),
                );
            }
            if req.body.is_some() {
                headers.push(("Content-Type", "application/json"));
            }
            let (tx, rx) = mpsc::channel();
            let answers = tx.clone();
            let call = {
                let mut state = lock(&turn.control.0);
                if state.generation != turn.generation {
                    return Err(cancelled());
                }
                state.active = Some(tx);
                session.start(
                    &url,
                    &headers,
                    req.body.map(|body| body.to_string().into_bytes()),
                    req.timeout,
                    move |event| {
                        let _ = answers.send(Packet::Answer(event));
                    },
                )
            };
            let result = match &call {
                Some(_) => receive(&rx, turn, req.timeout, &mut chunk),
                None => Err(Problem::Unreachable),
            };
            lock(&turn.control.0).active.take();
            match result? {
                None => return Ok(()),
                Some(next) if next.starts_with('/') => url = format!("{}{next}", origin(&url)),
                Some(next) => url = next,
            }
        }
        Err(Problem::Unreachable)
    }
}

/// Where a redirect points, or nothing once the answer is complete.
fn receive(
    rx: &mpsc::Receiver<Packet>,
    turn: &Turn<'_>,
    timeout: Duration,
    chunk: &mut impl FnMut(&[u8]) -> Result<(), Problem>,
) -> Result<Option<String>, Problem> {
    let started = Instant::now();
    let (mut status, mut error) = (0, Vec::new());
    loop {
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
        let Packet::Answer(event) = packet else {
            return Err(cancelled());
        };
        match event {
            Event::Status(301 | 302 | 303 | 307 | 308, Some(next)) => return Ok(Some(next)),
            Event::Status(code, _) => status = code,
            Event::Bytes(bytes) if (200..300).contains(&status) => chunk(&bytes)?,
            Event::Bytes(bytes) => {
                error.extend(
                    bytes
                        .into_iter()
                        .take(65536usize.saturating_sub(error.len())),
                );
            }
            Event::Failed => return Err(Problem::Unreachable),
            Event::End if (200..300).contains(&status) => return Ok(None),
            Event::End if status == 0 => return Err(Problem::Unreachable),
            Event::End => {
                return Err(Problem::response(
                    Some(status),
                    &String::from_utf8_lossy(&error),
                    false,
                ));
            }
        }
    }
}
