//! Loopback only. Every fixture has a finite script and joins its worker.

use prev_assist::{
    Chat, Content, Event, ModelChoice, Problem, Provider, ToolResult, ToolSpec, find_server, list,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);
const SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
const DONE: &str = "data: [DONE]\n\n";

struct Request {
    path: String,
    headers: String,
    body: Value,
}

fn accept(listener: &TcpListener) -> (TcpStream, Request) {
    let start = Instant::now();
    listener.set_nonblocking(true).unwrap();
    let mut socket = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < WAIT => {
                thread::sleep(Duration::from_millis(2))
            }
            Err(e) => panic!("waiting for request: {e}"),
        }
    };
    socket.set_nonblocking(false).unwrap();
    socket.set_nodelay(true).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    let mut reader = BufReader::new(&mut socket);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let path = line.split_whitespace().nth(1).unwrap().to_owned();
    let (mut headers, mut len) = (String::new(), 0);
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line.trim().is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(s) = lower.strip_prefix("content-length:") {
            len = s.trim().parse().unwrap();
        }
        headers.push_str(&lower);
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).unwrap();
    let body = if len == 0 {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (
        socket,
        Request {
            path,
            headers,
            body,
        },
    )
}

fn listen() -> (String, TcpListener) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    (format!("http://{}", server.local_addr().unwrap()), server)
}

fn serve(replies: Vec<String>) -> (String, JoinHandle<Vec<Request>>) {
    let (url, listener) = listen();
    let handle = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut socket, req) = accept(&listener);
                socket.write_all(reply.as_bytes()).unwrap();
                req
            })
            .collect()
    });
    (url, handle)
}

fn json_reply(status: u16, v: Value) -> String {
    let body = v.to_string();
    format!(
        "HTTP/1.1 {status} Reply\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn sse(events: &[Value]) -> String {
    events.iter().fold(SSE.to_owned(), |mut s, v| {
        s.push_str(&format!("data: {v}\n\n"));
        s
    })
}

fn delta(text: &str) -> Value {
    json!({"choices":[{"delta":{"content":text}}]})
}

fn answer(text: &str) -> String {
    sse(&[delta(text)]) + DONE
}

fn call() -> String {
    sse(&[
        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}),
    ]) + DONE
}

fn choice(provider: Provider, address: &str) -> ModelChoice {
    ModelChoice {
        provider,
        address: Some(address.into()),
        model: "fixture".into(),
        context: None,
        vision: None,
    }
}

fn start(c: ModelChoice) -> (Chat, Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    let key = c.provider.needs_key().then(|| "fixture-secret".into());
    let chat = Chat::start(
        c,
        key,
        "test instructions".into(),
        vec![ToolSpec {
            name: "read".into(),
            description: "read".into(),
            schema: json!({"type":"object"}),
        }],
        move |e| {
            let _ = tx.send(e);
        },
    )
    .unwrap();
    (chat, rx)
}

fn recv(rx: &Receiver<Event>) -> Event {
    rx.recv_timeout(WAIT).unwrap()
}

fn text(rx: &Receiver<Event>, expected: &str) {
    let e = recv(rx);
    assert!(matches!(&e, Event::Text(t) if t == expected), "{e:?}");
}

fn done(rx: &Receiver<Event>) {
    let e = recv(rx);
    assert!(matches!(e, Event::Done), "{e:?}");
}

/// Hands the chat to Helper, which answers "fine".
fn claude_goes_on(chat: &Chat, rx: &Receiver<Event>, url: &str) {
    chat.set_model(
        choice(Provider::Anthropic, url),
        Some("fixture-secret".into()),
    );
    chat.say("second");
    text(rx, "fine");
    done(rx);
}

fn results(rx: &Receiver<Event>) -> Vec<ToolResult> {
    let Event::ToolCalls(calls) = recv(rx) else {
        panic!("expected ToolCalls")
    };
    calls
        .into_iter()
        .map(|call| {
            assert_eq!(call.name, "read");
            ToolResult {
                id: call.id,
                content: vec![
                    Content::Text(call.arguments.to_string()),
                    Content::Png(vec![1, 2, 3]),
                ],
                failed: false,
            }
        })
        .collect()
}

fn closed(socket: &mut TcpStream) {
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    match socket.read(&mut [0]) {
        Ok(0) => (),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ) => {}
        result => panic!("socket still open: {result:?}"),
    }
}

#[test]
fn streaming_utf8_stop_and_drop_cleanup() {
    // 1. Streams arrive before the server finishes; no auth header on OpenAiCompatible.
    let (url, listener) = listen();
    let (release, blocked) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut socket, req) = accept(&listener);
        assert!(!req.headers.contains("authorization:"));
        write!(socket, "{SSE}data: {}\r\n\r\n", delta("é—🎉")).unwrap();
        blocked.recv_timeout(WAIT).unwrap();
        write!(socket, "data: {}\n\n{DONE}", delta("second")).unwrap();
    });
    let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
    chat.say("stream");
    text(&rx, "é—🎉");
    release.send(()).unwrap();
    text(&rx, "second");
    done(&rx);
    server.join().unwrap();

    // 2. Multi-byte UTF-8 split across 1..=3 byte chunks works in SSE and NDJSON.
    for provider in [Provider::OpenAiCompatible, Provider::Ollama] {
        for width in 1..=3 {
            let (url, listener) = listen();
            let server = thread::spawn(move || {
                let (mut socket, _) = accept(&listener);
                let body = if provider == Provider::Ollama {
                    "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n{\"message\":{\"content\":\"é—🎉\"},\"done\":true}\r\n".into()
                } else {
                    answer("é—🎉")
                };
                for chunk in body.as_bytes().chunks(width) {
                    socket.write_all(chunk).unwrap();
                }
            });
            let (chat, rx) = start(choice(provider, &url));
            chat.say("split");
            text(&rx, "é—🎉");
            done(&rx);
            server.join().unwrap();
        }
    }

    // 3. Stop closes a stalled socket quickly and leaves the next turn clean.
    let (url, listener) = listen();
    let server = thread::spawn(move || {
        let (mut stalled, _) = accept(&listener);
        stalled
            .write_all(sse(&[delta("first")]).as_bytes())
            .unwrap();
        closed(&mut stalled);
        let (mut second, _) = accept(&listener);
        second.write_all(answer("fresh").as_bytes()).unwrap();
    });
    let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
    chat.say("stall");
    text(&rx, "first");
    // The stalled server never answers, so only Stop itself can end this.
    chat.stop();
    assert!(matches!(rx.recv_timeout(WAIT), Ok(Event::Stopped)));
    chat.say("continue");
    text(&rx, "fresh");
    done(&rx);
    server.join().unwrap();

    // 4. Dropping 20 active chats closes every socket and disconnects every worker.
    let (url, listener) = listen();
    for _ in 0..20 {
        let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
        chat.say("stall");
        let (mut socket, _) = accept(&listener);
        socket.write_all(sse(&[delta("ready")]).as_bytes()).unwrap();
        text(&rx, "ready");
        drop(chat);
        closed(&mut socket);
        assert!(matches!(
            rx.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }
}

#[test]
fn redirects_strip_keys_and_block_post_body_forwarding() {
    for (provider, header) in [
        (Provider::Anthropic, "x-api-key"),
        (Provider::OpenAi, "authorization"),
        (Provider::Gemini, "x-goog-api-key"),
    ] {
        let (target, b) = serve(vec![json_reply(200, json!({"data":[],"models":[]}))]);
        let (origin, a) = serve(vec![format!(
            "HTTP/1.1 302 Found\r\nLocation: {target}/redirected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )]);
        list(provider, Some("fixture-secret"), Some(&origin)).unwrap();
        let src = a.join().unwrap().remove(0);
        assert!(
            src.headers.contains(header)
                && src.headers.contains("fixture-secret")
                && !src.path.contains("fixture-secret")
        );
        let dst = b.join().unwrap().remove(0);
        assert_eq!(dst.path, "/redirected");
        for forbidden in [
            "authorization:",
            "x-api-key:",
            "x-goog-api-key:",
            "fixture-secret",
        ] {
            assert!(!dst.headers.contains(forbidden), "{forbidden}");
        }
    }

    // Cross-origin 307 never forwards a POST body containing student work.
    let (target_url, target) = listen();
    target.set_nonblocking(true).unwrap();
    let (origin, s) = serve(vec![format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: {target_url}/must-not-receive\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )]);
    let (chat, rx) = start(choice(Provider::OpenAi, &origin));
    chat.say("private-student-work");
    assert!(matches!(recv(&rx), Event::Failed(_)));
    assert!(
        s.join()
            .unwrap()
            .remove(0)
            .body
            .to_string()
            .contains("private-student-work")
    );
    assert!(matches!(target.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
}

#[test]
fn failures_refusals_and_malformed_streams_never_succeed() {
    // 1. HTTP status mapping.
    for (status, problem) in [
        (401, Problem::Key),
        (403, Problem::Key),
        (402, Problem::NoCredit),
        (404, Problem::NoSuchModel),
        (429, Problem::RateLimited("wait".into())),
        (500, Problem::Unavailable),
        (529, Problem::Unavailable),
    ] {
        let (url, s) = serve(vec![json_reply(
            status,
            json!({"error":"{\"message\":\"wait\"}"}),
        )]);
        let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
        chat.say("fail");
        assert!(matches!(recv(&rx), Event::Failed(e) if e == problem));
        s.join().unwrap();
    }

    // 2. Broken, partial-call, and truncated SSE streams fail cleanly.
    let partial_call = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"x","function":{"name":"read","arguments":"{}"}}]}}]});
    for response in [
        format!("{SSE}data: {{broken\n\n{DONE}"),
        sse(&[partial_call]),
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 500\r\n\r\ndata: {\"choices\":".into(),
    ] {
        let (url, s) = serve(vec![response]);
        let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
        chat.say("fail");
        assert!(matches!(recv(&rx), Event::Failed(Problem::Other(_) | Problem::Unreachable)));
        s.join().unwrap();
    }

    // 3. Provider refusals & error frames stop before tool execution.
    for (provider, frame, problem) in [
        (
            Provider::Anthropic,
            json!({"type":"message_delta","delta":{"stop_reason":"refusal"}}),
            Problem::Refused,
        ),
        (
            Provider::Anthropic,
            json!({"type":"error","error":{"type":"overloaded_error","message":"busy"}}),
            Problem::Unavailable,
        ),
        (
            Provider::Gemini,
            json!({"candidates":[{"finishReason":"SAFETY"}]}),
            Problem::Refused,
        ),
        (
            Provider::Gemini,
            json!({"candidates":[{"finishReason":"PROHIBITED_CONTENT"}]}),
            Problem::Refused,
        ),
        (
            Provider::Gemini,
            json!({"candidates":[{"finishReason":"RECITATION"}]}),
            Problem::Refused,
        ),
        (
            Provider::OpenAi,
            json!({"type":"response.output_item.done","item":{"type":"message","content":[{"type":"refusal"}]}}),
            Problem::Refused,
        ),
        (
            Provider::OpenAi,
            json!({"type":"response.failed","response":{"error":{"code":"rate_limit_exceeded","message":"slow down"}}}),
            Problem::RateLimited("slow down".into()),
        ),
        (
            Provider::OpenAiCompatible,
            json!({"choices":[{"finish_reason":"content_filter"}]}),
            Problem::Refused,
        ),
    ] {
        let (url, s) = serve(vec![sse(&[frame])]);
        let (chat, rx) = start(choice(provider, &url));
        chat.say("test");
        let e = recv(&rx);
        assert!(matches!(&e, Event::Failed(p) if p == &problem), "{e:?}");
        s.join().unwrap();
    }

    // 4. OpenAI Responses: trailing [DONE] ok only after completed; missing event type fails.
    let completed = sse(&[
        json!({"type":"response.output_text.delta","output_index":0,"delta":"ok"}),
        json!({"type":"response.completed","response":{"output":[]}}),
    ]) + DONE;
    let truncated =
        sse(&[json!({"type":"response.output_text.delta","output_index":0,"delta":"cut"})]) + DONE;
    let (url, s) = serve(vec![completed, truncated]);
    let (chat, rx) = start(choice(Provider::OpenAi, &url));
    chat.say("first");
    text(&rx, "ok");
    done(&rx);
    chat.say("second");
    text(&rx, "cut");
    assert!(matches!(recv(&rx), Event::Failed(Problem::Other(_))));
    s.join().unwrap();

    let malformed = sse(&[
        json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","id":"fc_1","status":"in_progress","call_id":"uncommitted","name":"read","arguments":""}}),
        json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_1","delta":"{\"page\":1}"}),
        json!({}),
    ]);
    let (url, s) = serve(vec![malformed]);
    let (chat, rx) = start(choice(Provider::OpenAi, &url));
    chat.say("test");
    assert!(matches!(recv(&rx), Event::Failed(Problem::Other(_))));
    s.join().unwrap();
}

#[test]
fn discovery_pagination_and_cloud_trials() {
    // 1. Ollama discovery timeout & capability probing.
    let (url, listener) = listen();
    let server = thread::spawn(move || {
        let (mut socket, _) = accept(&listener);
        closed(&mut socket);
    });
    let at = Instant::now();
    assert_eq!(find_server(Provider::Ollama, Some(&url)), None);
    // It waited for the server, then gave up by itself.
    assert!((Duration::from_millis(550)..WAIT).contains(&at.elapsed()));
    server.join().unwrap();

    let tags = json_reply(200, json!({"models":[{"name":"local:latest"}]}));
    let (url, s) = serve(vec![
        tags.clone(),
        tags,
        json_reply(
            200,
            json!({"capabilities":["completion","tools","vision"],"model_info":{"test.context_length":65536}}),
        ),
    ]);
    assert_eq!(find_server(Provider::Ollama, Some(&url)), Some(url.clone()));
    let models = list(Provider::Ollama, None, Some(&url)).unwrap();
    assert_eq!(
        (models[0].tools, models[0].vision, models[0].context),
        (Some(true), Some(true), Some(65536))
    );
    let reqs = s.join().unwrap();
    assert_eq!(
        reqs.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
        ["/api/tags", "/api/tags", "/api/show"]
    );
    assert_eq!(reqs[2].body["model"], "local:latest");

    // 2. Paginated model listing escapes cursors and filters chat models.
    let (url, s) = serve(vec![
        json_reply(
            200,
            json!({"data":[{"id":"older","created_at":"2024-01-01"}],"has_more":true,"last_id":"x&y"}),
        ),
        json_reply(
            200,
            json!({"data":[{"id":"newer","created_at":"2026-01-01"}]}),
        ),
    ]);
    assert_eq!(
        list(Provider::Anthropic, Some("key"), Some(&url)).unwrap()[0].id,
        "newer"
    );
    assert_eq!(s.join().unwrap()[1].path, "/v1/models?after_id=x%26y");

    let (url, s) = serve(vec![
        json_reply(
            200,
            json!({"models":[{"name":"models/gemini-other","supportedGenerationMethods":["countTokens"]}],"nextPageToken":"a+b="}),
        ),
        json_reply(
            200,
            json!({"models":[{"name":"models/gemini-test","supportedGenerationMethods":["generateContent"]}]}),
        ),
    ]);
    let models = list(Provider::Gemini, Some("key"), Some(&url)).unwrap();
    assert!(models.len() == 1 && models[0].id == "gemini-test");
    assert_eq!(
        s.join().unwrap()[1].path,
        "/v1beta/models?pageToken=a%2Bb%3D"
    );

    // 3. Cloud trials use non-streaming endpoints with provider-specific parameters.
    for (provider, path, body) in [
        (
            Provider::OpenAi,
            "/responses",
            json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"OK"}]}]}),
        ),
        (
            Provider::Anthropic,
            "/v1/messages",
            json!({"type":"message","content":[{"type":"text","text":"OK"}]}),
        ),
        (
            Provider::Gemini,
            "/v1beta/models/fixture:generateContent",
            json!({"candidates":[{"content":{"parts":[{"text":"OK"}]},"finishReason":"STOP"}]}),
        ),
        (
            Provider::OpenAiCompatible,
            "/chat/completions",
            json!({"choices":[{"message":{"content":"OK"}}]}),
        ),
    ] {
        let (url, s) = serve(vec![json_reply(200, body)]);
        prev_assist::test(&choice(provider, &url), Some("fixture-secret")).unwrap();
        let req = s.join().unwrap().remove(0);
        assert_eq!(req.path, path);
        if provider != Provider::Gemini {
            assert_eq!(req.body["stream"], false);
        }
        if provider == Provider::Anthropic {
            assert_eq!(req.body["max_tokens"], 8192);
        }
        if provider == Provider::OpenAi {
            assert!(req.body.get("instructions").is_none());
        }
        if provider == Provider::OpenAiCompatible {
            assert!(req.body.get("stream_options").is_none());
        }
    }
}

#[test]
fn provider_protocols_ollama_anthropic_gemini_responses_and_compatible() {
    // 1. Ollama uses num_ctx and places tool images in a follow-up user turn.
    let nd = |v: Value| {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n{v}\n"
        )
    };
    let (url, s) = serve(vec![
        nd(
            json!({"message":{"thinking":"reading","tool_calls":[{"function":{"name":"read","arguments":{"page":2}}}]},"done":true,"prompt_eval_count":30,"eval_count":6}),
        ),
        nd(json!({"message":{"content":"answer"},"done":true})),
    ]);
    let mut c = choice(Provider::Ollama, &url);
    c.context = Some(65536);
    let (chat, rx) = start(c);
    chat.say("read");
    assert!(matches!(recv(&rx), Event::Reasoning(t) if t == "reading"));
    chat.results(results(&rx));
    text(&rx, "answer");
    done(&rx);
    let req = s.join().unwrap();
    assert_eq!(
        (req[0].path.as_str(), &req[0].body["options"]["num_ctx"]),
        ("/api/chat", &json!(65536))
    );
    let m = &req[1].body["messages"];
    assert_eq!(
        (
            &m[2]["tool_calls"][0]["function"]["arguments"]["page"],
            &m[3]["role"]
        ),
        (&json!(2), &json!("tool"))
    );
    assert_eq!(
        m[4],
        json!({"role":"user","content":"The pictures the tools gave:","images":["AQID"]})
    );

    // 2. Anthropic keeps thinking+signature within a model, strips them on model switch.
    let first = sse(&[
        json!({"type":"message_start","message":{"usage":{"input_tokens":23,"cache_read_input_tokens":17,"cache_creation_input_tokens":3}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":" hidden "}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"abc"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"=+"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","name":"read","input":{},"id":"a"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_stop"}),
    ]);
    let last = sse(&[
        json!({"type":"content_block_start","content_block":{"type":"text","text":"ok"}}),
        json!({"type":"content_block_stop"}),
        json!({"type":"message_stop"}),
    ]);
    let (url, s) = serve(vec![first, last.clone(), last]);
    let mut c = choice(Provider::Anthropic, &format!("{url}/v1/messages/"));
    c.model = "claude-sonnet-5-5".into();
    let (chat, rx) = start(c.clone());
    chat.say("read");
    assert!(matches!(recv(&rx), Event::Reasoning(t) if t == " hidden "));
    let mut blocks = results(&rx);
    blocks[0].failed = true;
    chat.results(blocks);
    text(&rx, "ok");
    done(&rx);
    c.model = "claude-haiku-4-5".into();
    chat.set_model(c, Some("new-key".into()));
    chat.say("continue");
    text(&rx, "ok");
    done(&rx);
    let req = s.join().unwrap();
    assert!(
        req[0].path == "/v1/messages" && req[0].headers.contains("anthropic-version: 2023-06-01")
    );
    assert_eq!(
        (&req[0].body["max_tokens"], &req[0].body["cache_control"]),
        (&json!(128000), &json!({"type":"ephemeral"}))
    );
    assert_eq!(
        req[1].body["messages"][1]["content"][0],
        json!({"type":"thinking","thinking":" hidden ","signature":"abc=+"})
    );
    let res = &req[1].body["messages"][2]["content"][0];
    assert_eq!(
        (&res["is_error"], &res["content"][1]["source"]["data"]),
        (&json!(true), &json!("AQID"))
    );
    let r2 = req[2].body.to_string();
    assert!(
        req[2].body["max_tokens"] == 64000
            && !r2.contains("hidden")
            && !r2.contains("abc=+")
            && r2.contains("tool_use_id")
    );

    // 3. Gemini preserves thoughtSignature parts and passes API key via header only.
    let parts = json!([
        {"thought":true,"text":"plan","thoughtSignature":"sig-a"},
        {"functionCall":{"name":"read","args":{},"id":"call-a"},"thoughtSignature":"sig-b"}
    ]);
    let gem =
        |p: Value| sse(&[json!({"candidates":[{"content":{"parts":p},"finishReason":"STOP"}]})]);
    let (url, s) = serve(vec![gem(parts.clone()), gem(json!([{"text":"done"}]))]);
    let mut c = choice(Provider::Gemini, &url);
    c.model = "models/gemini-fixture".into();
    let (chat, rx) = start(c);
    chat.say("ask");
    assert!(matches!(recv(&rx), Event::Reasoning(_)));
    chat.results(results(&rx));
    text(&rx, "done");
    done(&rx);
    let req = s.join().unwrap();
    assert_eq!(
        req[0].path,
        "/v1beta/models/gemini-fixture:streamGenerateContent?alt=sse"
    );
    assert!(req[0].headers.contains("x-goog-api-key: fixture-secret"));
    assert_eq!(req[1].body["contents"][1]["parts"], parts);
    let fr = &req[1].body["contents"][2]["parts"][0]["functionResponse"];
    assert_eq!(
        (&fr["id"], &fr["parts"][0]["inlineData"]["data"]),
        (&json!("call-a"), &json!("AQID"))
    );

    // 4. OpenAI Responses pairs out-of-order tool results with images and never duplicates final text.
    let (url, s) = serve(vec![
        sse(&[
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","call_id":"a","name":"read","arguments":""}}),
            json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{\"p\":"}),
            json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"1}"}),
            json!({"type":"response.output_item.done","output_index":1,"item":{"type":"function_call","call_id":"b","name":"read","arguments":"{\"p\":2}"}}),
            json!({"type":"response.completed","response":{"output":[]}}),
        ]),
        sse(&[
            json!({"type":"response.output_text.delta","output_index":0,"delta":"ok"}),
            json!({"type":"response.completed","response":{"output":[{"type":"message","content":[{"type":"output_text","text":"ok"}]}]}}),
        ]),
    ]);
    let (chat, rx) = start(choice(Provider::OpenAi, &url));
    chat.say("ask");
    let mut calls = results(&rx);
    assert_eq!(calls.len(), 2);
    calls.reverse();
    chat.results(calls);
    text(&rx, "ok");
    done(&rx);
    let input = &s.join().unwrap()[1].body["input"];
    for (idx, id) in ["a", "b"].iter().enumerate() {
        assert_eq!(
            (&input[idx + 1]["call_id"], &input[idx + 3]["call_id"]),
            (&json!(*id), &json!(*id))
        );
        assert_eq!(
            input[idx + 3]["output"][0]["text"],
            json!({"p": idx + 1}).to_string()
        );
        assert_eq!(
            input[idx + 3]["output"][1]["image_url"],
            "data:image/png;base64,AQID"
        );
    }

    // 5. OpenAI-compatible indexed calls & vision setting.
    let asks = sse(&[
        json!({"choices":[{"delta":{"reasoning_content":"a","tool_calls":[
            {"index":1,"id":"b","function":{"name":"read","arguments":"{\"p\":"}},
            {"index":0,"id":"a","function":{"name":"read","arguments":"{\"p\":"}}
        ]}}]}),
        json!({"choices":[{"delta":{"reasoning":"b","tool_calls":[
            {"index":0,"function":{"arguments":"1}"}},{"index":1,"function":{"arguments":"2}"}}
        ]},"finish_reason":"tool_calls"}]}),
    ]) + DONE;
    for vision in [false, true] {
        let (url, s) = serve(vec![asks.clone(), answer("finished")]);
        let mut c = choice(Provider::OpenAiCompatible, &url);
        c.vision = Some(vision);
        let (chat, rx) = start(c);
        chat.say("read");
        for exp in ["a", "b"] {
            assert!(matches!(recv(&rx), Event::Reasoning(t) if t == exp));
        }
        let mut res = results(&rx);
        assert_eq!(res.len(), 2);
        chat.results(vec![res.pop().unwrap()]);
        chat.results(res);
        text(&rx, "finished");
        done(&rx);
        let req = s.join().unwrap();
        assert_eq!(
            req[0].body["stream_options"],
            json!({"include_usage": true})
        );
        let m = &req[1].body["messages"];
        assert_eq!(
            (&m[3]["tool_call_id"], &m[4]["tool_call_id"]),
            (&json!("a"), &json!("b"))
        );
        assert_eq!(m.to_string().contains("data:image/png;base64,AQID"), vision);
        assert_eq!(m.to_string().contains("cannot see pictures"), !vision);
    }
}

#[test]
fn compaction_context_retry_and_stopped_call_results() {
    // 1. Compact or fallback-shorten preserves the latest turn and drops old images.
    for success in [true, false] {
        let summary = if success {
            json_reply(200, json!({"choices":[{"message":{"content":"summary"}}]}))
        } else {
            json_reply(500, json!({"error":"busy"}))
        };
        let (url, s) = serve(vec![
            call(),
            answer("old answer"),
            sse(&[
                delta("recent answer"),
                json!({"choices":[],"usage":{"prompt_tokens":81}}),
            ]) + DONE,
            summary,
            answer("new answer"),
        ]);
        let mut c = choice(Provider::OpenAiCompatible, &url);
        c.context = Some(100);
        let (chat, rx) = start(c);
        chat.say("old question");
        chat.results(results(&rx));
        text(&rx, "old answer");
        done(&rx);
        chat.say("recent question");
        text(&rx, "recent answer");
        done(&rx);
        chat.say("new question");
        assert!(matches!(recv(&rx), Event::Compacting));
        assert!(matches!(
            (success, recv(&rx)),
            (true, Event::Compacted) | (false, Event::Shortened)
        ));
        text(&rx, "new answer");
        done(&rx);
        let req = s.join().unwrap();
        assert_eq!(req[3].body["stream"], false);
        let out = req[4].body.to_string();
        assert!(
            out.contains("recent question")
                && out.contains("new question")
                && !out.contains("AQID")
        );
        assert!(out.contains(if success { "summary" } else { "left out" }));
    }

    // 2. Context-limit 400 shortens and retries once; stopped/unanswered tool calls get synthetic result.
    let too_long = json_reply(400, json!({"error":"too many tokens"}));
    let (url, s) = serve(vec![call(), answer("old"), too_long.clone(), too_long]);
    let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
    chat.say("first");
    chat.results(results(&rx));
    text(&rx, "old");
    done(&rx);
    chat.say("second");
    assert!(matches!(recv(&rx), Event::Shortened));
    assert!(matches!(recv(&rx), Event::Failed(Problem::ContextTooSmall)));
    assert!(s.join().unwrap()[3].body.to_string().contains("left out"));

    for stop in [true, false] {
        let (url, s) = serve(vec![call(), answer("new")]);
        let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
        chat.say("first");
        let late = results(&rx);
        if stop {
            chat.stop();
            assert!(matches!(recv(&rx), Event::Stopped));
        }
        chat.say("continue");
        chat.results(late);
        text(&rx, "new");
        done(&rx);
        let body = s.join().unwrap()[1].body.to_string();
        assert!(body.contains("The user stopped this.") && !body.contains("AQID"));
    }
}

/// A Helper reply made of `blocks`, ended for `reason`.
fn claude(blocks: &[Value], reason: &str) -> String {
    let mut events = vec![];
    for (index, block) in blocks.iter().enumerate() {
        let (start, delta) = match block["type"].as_str().unwrap() {
            "thinking" => (
                json!({"type":"thinking","thinking":"","signature":""}),
                json!({"type":"signature_delta","signature":block["signature"]}),
            ),
            "tool_use" => (
                json!({"type":"tool_use","id":"a","name":"read","input":{}}),
                json!({"type":"input_json_delta","partial_json":block["partial"]}),
            ),
            _ => (json!({"type":"text","text":""}), block.clone()),
        };
        events.extend([
            json!({"type":"content_block_start","index":index,"content_block":start}),
            json!({"type":"content_block_delta","index":index,"delta":delta}),
            json!({"type":"content_block_stop","index":index}),
        ]);
    }
    events.push(json!({"type":"message_delta","delta":{"stop_reason":reason}}));
    events.push(json!({"type":"message_stop"}));
    sse(&events)
}

#[test]
fn a_claude_reply_cut_off_at_its_limit_says_so() {
    let thinking = json!({"type":"thinking","signature":"sig"});
    let words = json!({"type":"text_delta","text":"Half an answer"});
    let half_call = json!({"type":"tool_use","partial":"{\"page\":"});
    let whole_call = json!({"type":"tool_use","partial":"{\"page\":1}"});

    // Nothing usable came: the panel is told why, and no step runs.
    for blocks in [
        vec![thinking.clone()],
        vec![thinking.clone(), half_call.clone()],
        vec![whole_call],
    ] {
        let (url, s) = serve(vec![claude(&blocks, "max_tokens")]);
        let (chat, rx) = start(choice(Provider::Anthropic, &url));
        chat.say("test");
        let event = recv(&rx);
        assert!(
            matches!(&event, Event::Failed(Problem::Other(why)) if why.contains("length limit")),
            "{event:?}"
        );
        s.join().unwrap();
    }

    // Part of an answer stays, marked as cut off, and the chat goes on from
    // it. Thinking that was cut off is not sent back.
    let (url, s) = serve(vec![
        claude(&[words.clone(), thinking], "max_tokens"),
        claude(&[words], "end_turn"),
    ]);
    let (chat, rx) = start(choice(Provider::Anthropic, &url));
    chat.say("test");
    text(&rx, "Half an answer");
    assert!(matches!(recv(&rx), Event::Text(note) if note.contains("cut off")));
    done(&rx);
    chat.say("go on");
    text(&rx, "Half an answer");
    done(&rx);
    assert_eq!(
        s.join().unwrap()[1].body["messages"][1]["content"],
        json!([{"type":"text","text":"Half an answer"}])
    );

    // The same broken step in a reply that was not cut off is still refused.
    let (url, s) = serve(vec![claude(&[half_call], "tool_use")]);
    let (chat, rx) = start(choice(Provider::Anthropic, &url));
    chat.say("test");
    assert!(
        matches!(recv(&rx), Event::Failed(Problem::Other(why)) if !why.contains("length limit"))
    );
    s.join().unwrap();
}

#[test]
fn shortening_a_claude_chat_drops_thinking_signed_with_the_old_results() {
    let thinking = json!({"type":"thinking","signature":"signed-with-history"});
    let call = json!({"type":"tool_use","partial":"{\"page\":1}"});
    let words = |text: &str| json!({"type":"text_delta","text":text});
    let (url, s) = serve(vec![
        claude(&[thinking.clone(), call], "tool_use"),
        claude(&[thinking, words("old")], "end_turn"),
        json_reply(400, json!({"error":"prompt is too long"})),
        claude(&[words("new")], "end_turn"),
    ]);
    let (chat, rx) = start(choice(Provider::Anthropic, &url));
    chat.say("first");
    chat.results(results(&rx));
    text(&rx, "old");
    done(&rx);
    chat.say("second");
    assert!(matches!(recv(&rx), Event::Shortened));
    text(&rx, "new");
    done(&rx);
    let requests = s.join().unwrap();
    let whole = requests[2].body.to_string();
    let shortened = requests[3].body.to_string();
    assert!(whole.contains("signed-with-history") && whole.contains("AQID"));
    assert!(shortened.contains("left out") && shortened.contains("old"));
    assert!(!shortened.contains("signed-with-history"));
}

#[test]
fn an_unreported_usage_does_not_hide_a_large_first_turn() {
    let (url, server) = serve(vec![
        sse(&[
            json!({"choices":[],"usage":{"prompt_tokens":90}}),
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}),
        ]) + DONE,
        answer("old answer"),
        json_reply(
            200,
            json!({"choices":[{"message":{"content":"first summary"}}]}),
        ),
        answer("next answer"),
    ]);
    let mut model = choice(Provider::OpenAiCompatible, &url);
    model.context = Some(100);
    let (chat, rx) = start(model);
    chat.say("first question");
    chat.results(results(&rx));
    text(&rx, "old answer");
    done(&rx);
    chat.say("next question");
    assert!(matches!(recv(&rx), Event::Compacting));
    assert!(matches!(recv(&rx), Event::Compacted));
    text(&rx, "next answer");
    done(&rx);
    let requests = server.join().unwrap();
    let last = requests[3].body.to_string();
    assert!(
        last.contains("first summary") && last.contains("next question") && !last.contains("AQID")
    );
}

#[test]
fn switching_models_rejects_a_late_tool_reply() {
    let (url, server) = serve(vec![call(), answer("next answer")]);
    let mut model = choice(Provider::OpenAiCompatible, &url);
    let (chat, rx) = start(model.clone());
    chat.say("first");
    let late = results(&rx);
    model.model = "second".into();
    chat.set_model(model, None);
    chat.results(late);
    chat.say("next question");
    text(&rx, "next answer");
    done(&rx);
    let requests = server.join().unwrap();
    let last = requests[1].body.to_string();
    assert!(last.contains("next question") && last.contains("stopped") && !last.contains("AQID"));
}

#[test]
fn a_question_that_failed_goes_once_with_the_next_one() {
    let busy = json_reply(529, json!({"error":"busy"}));
    let refused = json_reply(400, json!({"error":"no pictures here"}));
    for (reply, asked, next, sent) in [
        (&busy, "question", "question", "question"),
        (&busy, "question", "try again", "question\n\ntry again"),
        (&refused, "picture", "words", "words"),
    ] {
        let (url, s) = serve(vec![reply.clone(), answer("fine")]);
        let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
        chat.say(asked);
        assert!(matches!(recv(&rx), Event::Failed(_)));
        chat.say(next);
        text(&rx, "fine");
        done(&rx);
        let body = &s.join().unwrap()[1].body;
        let messages = body["messages"].as_array().unwrap();
        let users: Vec<_> = (messages.iter()).filter(|m| m["role"] == "user").collect();
        assert_eq!(users.len(), 1, "{messages:?}");
        assert_eq!(users[0]["content"], sent);
    }
}

#[test]
fn gemini_and_openai_replies_cut_off_at_the_limit_say_so() {
    let gemini = |text: &str, end: Value| json!({"candidates":[{"content":{"parts":[{"text":text}]},"finishReason":end}]});
    let delta =
        json!({"type":"response.output_text.delta","output_index":0,"delta":"Half an answer"});
    let incomplete = |reason: &str| {
        json!({"type":"response.incomplete","response":{
        "status":"incomplete","incomplete_details":{"reason":reason},"output":[]}})
    };
    let replies = [
        (
            Provider::Gemini,
            vec![
                gemini("Half an ", Value::Null),
                gemini("answer", json!("MAX_TOKENS")),
            ],
        ),
        (
            Provider::OpenAi,
            vec![delta.clone(), incomplete("max_output_tokens")],
        ),
    ];
    for (provider, frames) in replies {
        let (url, s) = serve(vec![sse(&frames), sse(&frames)]);
        let (chat, rx) = start(choice(provider, &url));
        chat.say("test");
        let mut shown = String::new();
        while let Event::Text(part) = recv(&rx) {
            shown.push_str(&part);
        }
        assert!(
            shown.starts_with("Half an answer") && shown.contains("cut off"),
            "{shown}"
        );
        chat.say("go on");
        text(
            &rx,
            if provider == Provider::Gemini {
                "Half an "
            } else {
                "Half an answer"
            },
        );
        let body = s.join().unwrap()[1].body.to_string();
        assert!(body.contains("Half an answer"), "{body}");
    }

    let (url, s) = serve(vec![sse(&[delta, incomplete("content_filter")])]);
    let (chat, rx) = start(choice(Provider::OpenAi, &url));
    chat.say("test");
    text(&rx, "Half an answer");
    assert!(matches!(recv(&rx), Event::Failed(Problem::Refused)));
    s.join().unwrap();
}

fn lines(v: Value) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n{v}\n"
    )
}

#[test]
fn local_replies_cut_off_at_the_limit_say_so() {
    let ollama =
        |message: Value| lines(json!({"message":message,"done":true,"done_reason":"length"}));
    let compatible =
        |delta: Value| sse(&[json!({"choices":[{"delta":delta,"finish_reason":"length"}]})]) + DONE;
    for (provider, words, thinking) in [
        (
            Provider::Ollama,
            ollama(json!({"content":"Half an answer"})),
            ollama(json!({"thinking":"hm"})),
        ),
        (
            Provider::OpenAiCompatible,
            compatible(json!({"content":"Half an answer"})),
            compatible(json!({"reasoning_content":"hm"})),
        ),
    ] {
        let (url, s) = serve(vec![words, thinking]);
        let (chat, rx) = start(choice(provider, &url));
        chat.say("test");
        text(&rx, "Half an answer");
        let note = recv(&rx);
        assert!(
            matches!(&note, Event::Text(t) if t.contains("cut off")),
            "{provider:?}: {note:?}"
        );
        done(&rx);
        chat.say("go on");
        assert!(matches!(recv(&rx), Event::Reasoning(t) if t == "hm"));
        let end = recv(&rx);
        assert!(
            matches!(&end, Event::Failed(Problem::Other(why)) if why.contains("length limit")),
            "{provider:?}: {end:?}"
        );
        assert!(
            s.join().unwrap()[1]
                .body
                .to_string()
                .contains("Half an answer")
        );
    }

    let (url, s) = serve(vec![compatible(
        json!({"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{\"p\":"}}]}),
    )]);
    let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
    chat.say("test");
    assert!(
        matches!(recv(&rx), Event::Failed(Problem::Other(why)) if why.contains("length limit"))
    );
    s.join().unwrap();
}

#[test]
fn a_model_that_only_thinks_in_its_trial_can_be_added() {
    let message = json!({"role":"assistant","content":"","reasoning_content":"hm"});
    let (url, s) = serve(vec![
        json_reply(
            200,
            json!({"message":{"content":"","thinking":"hm"},"done":true,"done_reason":"length"}),
        ),
        json_reply(
            200,
            json!({"choices":[{"message":message,"finish_reason":"length"}]}),
        ),
        json_reply(404, json!({"error":"no such model"})),
    ]);
    for provider in [Provider::Ollama, Provider::OpenAiCompatible] {
        assert_eq!(prev_assist::test(&choice(provider, &url), None), Ok(()));
    }
    assert_eq!(
        prev_assist::test(&choice(Provider::Ollama, &url), None),
        Err(Problem::NoSuchModel)
    );
    s.join().unwrap();
}

#[test]
fn a_summary_that_was_cut_off_does_not_replace_the_chat() {
    let (url, s) = serve(vec![
        call(),
        answer("old answer"),
        sse(&[
            delta("recent answer"),
            json!({"choices":[],"usage":{"prompt_tokens":81}}),
        ]) + DONE,
        json_reply(
            200,
            json!({"choices":[{"message":{"content":"half a summary"},"finish_reason":"length"}]}),
        ),
        answer("new answer"),
    ]);
    let mut c = choice(Provider::OpenAiCompatible, &url);
    c.context = Some(100);
    let (chat, rx) = start(c);
    chat.say("old question");
    chat.results(results(&rx));
    text(&rx, "old answer");
    done(&rx);
    chat.say("recent question");
    text(&rx, "recent answer");
    done(&rx);
    chat.say("new question");
    assert!(matches!(recv(&rx), Event::Compacting));
    let next = recv(&rx);
    assert!(matches!(next, Event::Shortened), "{next:?}");
    text(&rx, "new answer");
    done(&rx);
    let last = s.join().unwrap()[4].body.to_string();
    assert!(last.contains("old question") && last.contains("old answer"));
    assert!(!last.contains("half a summary"));
}

#[test]
fn a_gemini_answer_its_filter_stopped_says_so() {
    let frame = |parts: Value, end: Value| json!({"candidates":[{"content":{"parts":parts},"finishReason":end}]});
    for reason in [
        "SAFETY",
        "PROHIBITED_CONTENT",
        "RECITATION",
        "BLOCKLIST",
        "SPII",
    ] {
        let (url, s) = serve(vec![sse(&[
            frame(json!([{"text":"Half an answer"}]), Value::Null),
            frame(json!([]), json!(reason)),
        ])]);
        let (chat, rx) = start(choice(Provider::Gemini, &url));
        chat.say("test");
        text(&rx, "Half an answer");
        let note = recv(&rx);
        assert!(
            matches!(&note, Event::Text(t) if t.contains("filter stopped")),
            "{reason}: {note:?}"
        );
        done(&rx);
        s.join().unwrap();
    }

    let call = json!([{"text":"Let me look."},{"functionCall":{"name":"read","args":{}}}]);
    let (url, s) = serve(vec![sse(&[frame(call, json!("SAFETY"))])]);
    let (chat, rx) = start(choice(Provider::Gemini, &url));
    chat.say("test");
    text(&rx, "Let me look.");
    let end = recv(&rx);
    assert!(matches!(end, Event::Failed(Problem::Refused)), "{end:?}");
    s.join().unwrap();
}

fn no_blank_text(body: &Value) {
    for message in body["messages"].as_array().unwrap() {
        let blocks = message["content"].as_array().into_iter().flatten();
        for block in blocks
            .flat_map(|b| std::iter::once(b).chain(b["content"].as_array().into_iter().flatten()))
        {
            assert!(
                block["type"] != "text" || !block["text"].as_str().unwrap().trim().is_empty(),
                "{message}"
            );
        }
        assert!(
            message["role"] != "assistant" || message["content"] != json!([]),
            "{message}"
        );
    }
}

#[test]
fn a_chat_goes_on_with_claude_after_gemini_or_a_local_model() {
    let gemini = |parts: Value| {
        sse(&[json!({"candidates":[{"content":{"parts":parts},"finishReason":"STOP"}]})])
    };
    let blank_then_call = sse(&[
        delta("\n\n"),
        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}),
    ]) + DONE;
    let claude_answer = claude(&[json!({"type":"text_delta","text":"fine"})], "end_turn");

    for signed in [
        json!([{"text":"ok"},{"text":"","thoughtSignature":"s"}]),
        json!([{"text":"","thoughtSignature":"s"}]),
    ] {
        let words = signed[0]["text"] == "ok";
        let (url, s) = serve(vec![gemini(signed), claude_answer.clone()]);
        let (chat, rx) = start(choice(Provider::Gemini, &url));
        chat.say("first");
        if words {
            text(&rx, "ok");
        }
        done(&rx);
        claude_goes_on(&chat, &rx, &url);
        let body = &s.join().unwrap()[1].body;
        no_blank_text(body);
        assert_eq!(body.to_string().contains(r#""text":"ok""#), words);
    }

    let (url, s) = serve(vec![blank_then_call, answer("read it"), claude_answer]);
    let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
    chat.say("first");
    text(&rx, "\n\n");
    let mut empty = results(&rx);
    empty[0].content = vec![Content::Text(String::new())];
    chat.results(empty);
    text(&rx, "read it");
    done(&rx);
    claude_goes_on(&chat, &rx, &url);
    let body = &s.join().unwrap()[2].body;
    no_blank_text(body);
    assert_eq!(body["messages"][1]["content"][0]["type"], "tool_use");
    assert_eq!(body["messages"][2]["content"][0]["type"], "tool_result");
}

#[test]
fn pictures_of_the_chat_wait_while_a_model_cannot_see_them() {
    let (url, s) = serve(vec![
        call(),
        answer("seen"),
        answer("read"),
        answer("seen again"),
    ]);
    let mut c = choice(Provider::OpenAiCompatible, &url);
    let (chat, rx) = start(c.clone());
    chat.say_with_images("look".into(), vec![b"\x04\x05\x06".as_slice().into()]);
    chat.results(results(&rx));
    text(&rx, "seen");
    done(&rx);
    for (vision, question, reply) in [(false, "second", "read"), (true, "third", "seen again")] {
        c.vision = Some(vision);
        chat.set_model(c.clone(), None);
        chat.say(question);
        text(&rx, reply);
        done(&rx);
    }
    let requests = s.join().unwrap();
    for (request, pictures) in requests[1..].iter().zip([true, false, true]) {
        let body = request.body.to_string();
        for encoded in ["AQID", "BAUG"] {
            assert_eq!(body.contains(encoded), pictures, "{body}");
        }
        assert_eq!(body.contains("cannot see pictures"), !pictures);
        assert_eq!(body.contains("image_url"), pictures);
    }
}
