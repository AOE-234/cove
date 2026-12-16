//! In-process tool call channel for the Side Assistant, plus the optional
//! JSON-RPC 2.0 local socket control channel used by `prev --mcp`.

use std::io;
use std::sync::{Arc, Mutex, mpsc};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Control channel protocol version reported by `ping`.
#[cfg(feature = "mcp")]
pub const PROTOCOL: u32 = 1;

/// JSON-RPC error codes, and prev's own.
pub mod code {
    #[cfg(feature = "mcp")]
    pub const PARSE_ERROR: i64 = -32700;
    #[cfg(feature = "mcp")]
    pub const INVALID_REQUEST: i64 = -32600;
    #[cfg(feature = "mcp")]
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    pub const NO_ANSWER: i64 = -32000;
    pub const OFF: i64 = -32001;
    #[cfg(feature = "mcp")]
    pub const DECLINED: i64 = -32002;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Error {
    pub code: i64,
    pub message: String,
}

impl Error {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for Error {}

/// A tool call request for the app to answer from any thread.
#[derive(Clone)]
pub struct Call {
    pub method: String,
    pub params: Value,
    reply: Reply,
}

impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call")
            .field("method", &self.method)
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

impl Call {
    /// An in-process call (used by the Side Assistant panel), delivering its
    /// result to `on_done` on a background thread.
    pub fn local(
        method: &str,
        params: Value,
        on_done: impl FnOnce(Result<Value, Error>) + Send + 'static,
    ) -> Call {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let outcome = loop {
                match receiver.recv() {
                    Ok(Event::Note(_)) => {}
                    Ok(Event::Done(outcome)) => break outcome,
                    Err(_) => break Err(Error::new(code::NO_ANSWER, "prev did not answer")),
                }
            };
            on_done(outcome);
        });
        Call {
            method: method.to_owned(),
            params,
            reply: Reply(Arc::new(Mutex::new(Some(sender)))),
        }
    }

    pub fn reply(&self, result: Result<Value, Error>) {
        self.reply.send(result);
    }

    #[cfg(feature = "mcp")]
    pub fn note(&self, method: &str, params: Value) {
        self.reply.note(serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }));
    }
}

#[derive(Clone)]
struct Reply(Arc<Mutex<Option<mpsc::Sender<Event>>>>);

enum Event {
    #[allow(dead_code)]
    Note(Value),
    Done(Result<Value, Error>),
}

impl Reply {
    fn send(&self, result: Result<Value, Error>) {
        if let Some(sender) = self
            .0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
        {
            let _ = sender.send(Event::Done(result));
        }
    }

    #[cfg(feature = "mcp")]
    fn note(&self, note: Value) {
        if let Some(sender) = self
            .0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
        {
            let _ = sender.send(Event::Note(note));
        }
    }
}

#[cfg(not(feature = "mcp"))]
#[derive(Debug, Clone)]
pub struct Address;

#[cfg(not(feature = "mcp"))]
pub fn address() -> io::Result<Address> {
    Ok(Address)
}

#[cfg(not(feature = "mcp"))]
pub fn serve(_address: Address, _on_call: impl Fn(Call) + Send + Sync + 'static) -> io::Result<()> {
    Ok(())
}

#[cfg(feature = "mcp")]
mod ipc {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    use interprocess::local_socket::{ListenerOptions, Name, Stream, prelude::*};

    const MAX_LINE: usize = 64 << 20;

    #[derive(Deserialize)]
    struct Request {
        jsonrpc: Option<String>,
        id: Option<Value>,
        method: Option<String>,
        #[serde(default)]
        params: Value,
    }

    #[derive(Serialize)]
    struct Response<'a> {
        jsonrpc: &'static str,
        id: &'a Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<Error>,
    }

    #[derive(Debug, Clone)]
    pub struct Address {
        pub(super) name: Name<'static>,
        pub(super) file: Option<std::path::PathBuf>,
    }

    pub const SOCKET_NAME: &str = "control.sock";

    pub fn address() -> io::Result<Address> {
        use interprocess::local_socket::{GenericFilePath, ToFsName};
        let dir = prev_store::paths::runtime_dir()
            .ok_or_else(|| io::Error::other("no runtime folder for the control socket"))?;
        let file = dir.join(SOCKET_NAME);
        Ok(Address {
            name: file.clone().to_fs_name::<GenericFilePath>()?,
            file: Some(file),
        })
    }

    pub fn serve(
        address: Address,
        on_call: impl Fn(Call) + Send + Sync + 'static,
    ) -> io::Result<()> {
        if let Some(dir) = address.file.as_ref().and_then(|file| file.parent()) {
            std::fs::create_dir_all(dir)?;
        }
        let listener = ListenerOptions::new()
            .name(address.name)
            .try_overwrite(true)
            .create_sync()?;
        if let Some(file) = &address.file {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
        }
        let on_call = Arc::new(on_call);
        std::thread::Builder::new()
            .name("prev-control".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let on_call = Arc::clone(&on_call);
                    let _ = std::thread::Builder::new()
                        .name("prev-control-client".into())
                        .spawn(move || {
                            let _ = serve_connection(stream, &*on_call);
                        });
                }
            })?;
        Ok(())
    }

    fn serve_connection(stream: Stream, on_call: &dyn Fn(Call)) -> io::Result<()> {
        let (receive, mut send) = stream.split();
        let mut lines = BufReader::new(receive);
        let mut line = Vec::new();
        loop {
            line.clear();
            let read = (&mut lines)
                .take(MAX_LINE as u64 + 1)
                .read_until(b'\n', &mut line)?;
            if read == 0 {
                return Ok(());
            }
            if line.len() > MAX_LINE {
                return Err(io::Error::other("request too long"));
            }
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let mut note = |mut bytes: Vec<u8>| {
                bytes.push(b'\n');
                let _ = send.write_all(&bytes);
                let _ = send.flush();
            };
            if let Some(reply) = answer(&line, on_call, &mut note) {
                send.write_all(&reply)?;
                send.flush()?;
            }
        }
    }

    pub(super) fn answer(
        line: &[u8],
        on_call: &dyn Fn(Call),
        note: &mut dyn FnMut(Vec<u8>),
    ) -> Option<Vec<u8>> {
        let null = Value::Null;
        let respond = |id: &Value, outcome: Result<Value, Error>| {
            let (result, error) = match outcome {
                Ok(result) => (Some(result), None),
                Err(error) => (None, Some(error)),
            };
            let mut bytes = serde_json::to_vec(&Response {
                jsonrpc: "2.0",
                id,
                result,
                error,
            })
            .unwrap_or_default();
            bytes.push(b'\n');
            bytes
        };
        let request: Request = match serde_json::from_slice(line) {
            Ok(request) => request,
            Err(error) => {
                return Some(respond(
                    &null,
                    Err(Error::new(code::PARSE_ERROR, error.to_string())),
                ));
            }
        };
        let id = request.id.clone();
        let invalid = |msg: &str| {
            Some(respond(
                id.as_ref().unwrap_or(&null),
                Err(Error::new(code::INVALID_REQUEST, msg)),
            ))
        };
        if request.jsonrpc.as_deref() != Some("2.0") {
            return invalid("jsonrpc must be \"2.0\"");
        }
        let Some(method) = request.method else {
            return invalid("no method");
        };
        let (sender, receiver) = mpsc::channel();
        on_call(Call {
            method,
            params: request.params,
            reply: Reply(Arc::new(Mutex::new(Some(sender)))),
        });
        let outcome = loop {
            match receiver.recv() {
                Ok(Event::Note(params)) => note(serde_json::to_vec(&params).unwrap_or_default()),
                Ok(Event::Done(outcome)) => break outcome,
                Err(_) => break Err(Error::new(code::NO_ANSWER, "prev did not answer")),
            }
        };
        Some(respond(&request.id?, outcome))
    }

    pub struct Client {
        send: interprocess::local_socket::SendHalf,
        receive: BufReader<interprocess::local_socket::RecvHalf>,
        next_id: u64,
    }

    impl Client {
        pub fn connect(address: &Address) -> io::Result<Self> {
            let (receive, send) = Stream::connect(address.name.clone())?.split();
            Ok(Self {
                send,
                receive: BufReader::new(receive),
                next_id: 1,
            })
        }

        #[cfg(test)]
        pub fn call(&mut self, method: &str, params: Value) -> io::Result<Result<Value, Error>> {
            self.call_noting(method, params, &mut |_, _| {})
        }

        pub fn call_noting(
            &mut self,
            method: &str,
            params: Value,
            on_note: &mut dyn FnMut(&str, Value),
        ) -> io::Result<Result<Value, Error>> {
            let id = self.next_id;
            self.next_id += 1;
            let mut line = serde_json::to_vec(&serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            }))?;
            line.push(b'\n');
            self.send.write_all(&line)?;
            self.send.flush()?;
            #[derive(Deserialize)]
            struct WireReply {
                id: Value,
                result: Option<Value>,
                error: Option<Error>,
            }
            let reply = loop {
                let mut line = String::new();
                if self.receive.read_line(&mut line)? == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "prev closed the control channel",
                    ));
                }
                let message: Value = serde_json::from_str(&line)?;
                match (
                    message.get("id"),
                    message.get("method").and_then(Value::as_str),
                ) {
                    (None, Some(method)) => on_note(method, message["params"].clone()),
                    _ => break serde_json::from_value::<WireReply>(message)?,
                }
            };
            if reply.id != id {
                return Err(io::Error::other("the answer is for another request"));
            }
            Ok(match (reply.result, reply.error) {
                (_, Some(error)) => Err(error),
                (Some(result), None) => Ok(result),
                (None, None) => Ok(Value::Null),
            })
        }
    }
}

#[cfg(feature = "mcp")]
pub use ipc::*;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn local_calls_answer_their_callback() {
        let (sender, receiver) = mpsc::channel();
        let answered = sender.clone();
        let call = Call::local("echo", json!(42), move |outcome| {
            answered.send(outcome).unwrap();
        });
        call.reply(Ok(call.params.clone()));
        assert_eq!(receiver.recv().unwrap(), Ok(json!(42)));
        drop(Call::local("drop", Value::Null, move |outcome| {
            sender.send(outcome).unwrap();
        }));
        assert_eq!(receiver.recv().unwrap().unwrap_err().code, code::NO_ANSWER);
    }

    #[cfg(feature = "mcp")]
    mod mcp_tests {
        use super::*;

        struct TestAddress {
            _dir: tempfile::TempDir,
            address: Address,
        }

        impl TestAddress {
            fn new(test: &str) -> Self {
                use interprocess::local_socket::{GenericFilePath, ToFsName};
                let dir = tempfile::Builder::new()
                    .prefix("cove-ctl-")
                    .tempdir_in("/tmp")
                    .unwrap();
                let file = dir.path().join(format!("{test}.sock"));
                let address = Address {
                    name: file.clone().to_fs_name::<GenericFilePath>().unwrap(),
                    file: Some(file),
                };
                Self { _dir: dir, address }
            }
        }

        fn echo(call: Call) {
            match call.method.as_str() {
                "echo" => call.reply(Ok(call.params.clone())),
                "slow" => {
                    call.note("waiting", json!({ "message": "one" }));
                    call.note("waiting", json!({ "message": "two" }));
                    call.reply(Ok(json!("done")));
                }
                "fail" => call.reply(Err(Error::new(code::INVALID_PARAMS, "no"))),
                "drop" => {}
                _ => call.reply(Err(Error::new(code::METHOD_NOT_FOUND, "unknown"))),
            }
        }

        #[test]
        fn calls_notes_and_errors_work_over_ipc() {
            let addr = TestAddress::new("ipc");
            serve(addr.address.clone(), echo).unwrap();
            let mut client = Client::connect(&addr.address).unwrap();
            assert_eq!(
                client.call("echo", json!({"n": 1})).unwrap(),
                Ok(json!({"n": 1}))
            );
            assert_eq!(
                client.call("fail", Value::Null).unwrap(),
                Err(Error::new(code::INVALID_PARAMS, "no"))
            );
            assert_eq!(
                client.call("nope", Value::Null).unwrap().unwrap_err().code,
                code::METHOD_NOT_FOUND
            );
            assert_eq!(
                client.call("drop", Value::Null).unwrap().unwrap_err().code,
                code::NO_ANSWER
            );
            let mut notes = Vec::new();
            let answer = client
                .call_noting("slow", Value::Null, &mut |m, p| {
                    notes.push(format!("{m}: {}", p["message"]))
                })
                .unwrap();
            assert_eq!(answer, Ok(json!("done")));
            assert_eq!(notes, ["waiting: \"one\"", "waiting: \"two\""]);
        }

        #[test]
        fn bad_requests_get_errors_and_notifications_nothing() {
            let on_call = |call: Call| call.reply(Ok(json!(true)));
            let parse = |line: &str| -> Value {
                serde_json::from_slice(&answer(line.as_bytes(), &on_call, &mut |_| {}).unwrap())
                    .unwrap()
            };
            assert_eq!(parse("{not json")["error"]["code"], code::PARSE_ERROR);
            assert_eq!(
                parse(r#"{"id":1,"method":"x"}"#)["error"]["code"],
                code::INVALID_REQUEST
            );
            assert_eq!(
                parse(r#"{"jsonrpc":"2.0","id":2}"#)["error"]["code"],
                code::INVALID_REQUEST
            );
            assert_eq!(
                parse(r#"{"jsonrpc":"2.0","id":"a","method":"x"}"#)["result"],
                true
            );
            assert!(answer(br#"{"jsonrpc":"2.0","method":"x"}"#, &on_call, &mut |_| {}).is_none());
        }
    }
}
