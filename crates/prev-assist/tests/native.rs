//! Loopback only. Every fixture has a finite script and joins its worker.
#![cfg(target_os = "macos")]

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
    let mut headers = String::new();
    let mut len = 0;
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line.trim().is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(s) = lower.strip_prefix("content-length:") {
            len = s.trim().parse().unwrap()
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
    (
        url,
        thread::spawn(move || {
            replies
                .into_iter()
                .map(|reply| {
                    let (mut socket, req) = accept(&listener);
                    socket.write_all(reply.as_bytes()).unwrap();
                    req
                })
                .collect()
        }),
    )
}
fn json_reply(status: u16, v: Value) -> String {
    let body = v.to_string();
    format!(
        "HTTP/1.1 {status} Reply\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
fn sse(events: &[Value]) -> String {
    let mut s = SSE.to_owned();
    for v in events {
        s.push_str(&format!("data: {v}\n\n"));
    }
    s
}
fn delta(text: &str) -> Value {
    json!({"choices":[{"delta":{"content":text}}]})
}
fn answer(text: &str) -> String {
    sse(&[delta(text)]) + DONE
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
fn receive(rx: &Receiver<Event>) -> Event {
    rx.recv_timeout(WAIT).unwrap()
}
fn text(rx: &Receiver<Event>, expected: &str) {
    let e = receive(rx);
    assert!(matches!(&e,Event::Text(t) if t==expected), "{e:?}");
}
fn done(rx: &Receiver<Event>) {
    let e = receive(rx);
    assert!(matches!(e, Event::Done), "{e:?}");
}
fn results(rx: &Receiver<Event>) -> Vec<ToolResult> {
    let e = receive(rx);
    let Event::ToolCalls(calls) = e else {
        panic!("{e:?}")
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

#[test]
fn streams_before_the_server_is_allowed_to_finish() {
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
}

#[test]
fn split_utf8_in_sse_and_ndjson() {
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
                    socket.write_all(chunk).unwrap()
                }
            });
            let (chat, rx) = start(choice(provider, &url));
            chat.say("split");
            text(&rx, "é—🎉");
            done(&rx);
            server.join().unwrap();
        }
    }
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
fn stop_closes_stalled_socket_and_next_turn_is_clean() {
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
    let at = Instant::now();
    chat.stop();
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)),
        Ok(Event::Stopped)
    ));
    assert!(at.elapsed() < Duration::from_secs(1));
    chat.say("continue");
    text(&rx, "fresh");
    done(&rx);
    server.join().unwrap();
}

#[test]
fn dropping_twenty_active_chats_releases_each_socket_and_worker() {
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
fn redirect_to_another_port_strips_all_provider_keys() {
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
        let source = a.join().unwrap().remove(0);
        assert!(source.headers.contains(header) && source.headers.contains("fixture-secret"));
        assert!(!source.path.contains("fixture-secret"));
        let dest = b.join().unwrap().remove(0);
        assert_eq!(dest.path, "/redirected");
        for name in [
            "authorization:",
            "x-api-key:",
            "x-goog-api-key:",
            "fixture-secret",
        ] {
            assert!(!dest.headers.contains(name), "{name}");
        }
    }
}

#[test]
fn failures_cannot_finish_as_answers_or_dispatch_partial_calls() {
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
        assert!(matches!(receive(&rx),Event::Failed(e) if e==problem));
        s.join().unwrap();
    }
    let call = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"x","function":{"name":"read","arguments":"{}"}}]}}]});
    for response in [format!("{SSE}data: {{broken\n\n{DONE}"),sse(&[call]),
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 500\r\n\r\ndata: {\"choices\":".into()]{
        let (url,s)=serve(vec![response]);
        let (chat,rx)=start(choice(Provider::OpenAiCompatible,&url));
        chat.say("fail");
        assert!(matches!(receive(&rx),Event::Failed(Problem::Other(_)|Problem::Unreachable)));
        s.join().unwrap();
    }
}

#[test]
fn discovery_deadline_and_ollama_capabilities() {
    let (url, listener) = listen();
    let server = thread::spawn(move || {
        let (mut socket, _) = accept(&listener);
        closed(&mut socket);
    });
    let at = Instant::now();
    assert_eq!(find_server(Provider::Ollama, Some(&url)), None);
    assert!((Duration::from_millis(550)..Duration::from_millis(1600)).contains(&at.elapsed()));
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
    let requests = s.join().unwrap();
    assert_eq!(
        requests.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
        ["/api/tags", "/api/tags", "/api/show"]
    );
    assert_eq!(requests[2].body["model"], "local:latest");
}

#[test]
fn mac_assistant_dependency_tree_stays_native() {
    let tree = std::process::Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "-p",
            "prev-assist",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .output()
        .unwrap();
    assert!(
        tree.status.success(),
        "{}",
        String::from_utf8_lossy(&tree.stderr)
    );
    let text = String::from_utf8(tree.stdout).unwrap();
    assert!(text.contains("objc2-foundation v"));
    for line in text.lines() {
        let name = line.split_whitespace().next().unwrap_or_default();
        assert!(
            ![
                "rig-core",
                "rig-reqwest",
                "reqwest",
                "rustls",
                "aws-lc-sys",
                "aws-lc-rs",
                "hyper-rustls",
                "tokio-rustls"
            ]
            .contains(&name),
            "{line}"
        );
    }
}

#[test]
fn ollama_uses_the_chosen_context_and_places_pictures_after_results() {
    let nd = |v: Value| {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n{v}\n"
        )
    };
    let (url, server) = serve(vec![
        nd(
            json!({"message":{"thinking":"reading","tool_calls":[{"function":{"name":"read","arguments":{"page":2}}}]},"done":true,"prompt_eval_count":30,"eval_count":6}),
        ),
        nd(json!({"message":{"content":"answer"},"done":true})),
    ]);
    let mut c = choice(Provider::Ollama, &url);
    c.context = Some(65536);
    let (chat, rx) = start(c);
    chat.say("read");
    assert!(matches!(receive(&rx),Event::Reasoning(t) if t=="reading"));
    chat.results(results(&rx));
    text(&rx, "answer");
    done(&rx);
    let req = server.join().unwrap();
    assert_eq!(req[0].path, "/api/chat");
    assert_eq!(req[0].body["options"]["num_ctx"], 65536);
    let m = &req[1].body["messages"];
    assert_eq!(m[2]["tool_calls"][0]["function"]["arguments"]["page"], 2);
    assert_eq!(m[3]["role"], "tool");
    assert_eq!(
        m[4],
        json!({"role":"user","content":"The pictures the tools gave:","images":["AQID"]})
    );
}

#[test]
fn anthropic_preserves_thinking_and_signatures_until_a_model_switch() {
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
    assert!(matches!(receive(&rx),Event::Reasoning(t) if t==" hidden "));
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
    assert_eq!(req[0].path, "/v1/messages");
    assert!(req[0].headers.contains("anthropic-version: 2023-06-01"));
    assert_eq!(req[0].body["max_tokens"], 128000);
    assert_eq!(req[0].body["cache_control"], json!({"type":"ephemeral"}));
    assert_eq!(
        req[1].body["messages"][1]["content"][0],
        json!({"type":"thinking","thinking":" hidden ","signature":"abc=+"})
    );
    let result = &req[1].body["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"][1]["source"]["data"], "AQID");
    assert_eq!(req[2].body["max_tokens"], 64000);
    assert!(!req[2].body.to_string().contains("hidden"));
    assert!(!req[2].body.to_string().contains("abc=+"));
    assert!(req[2].body.to_string().contains("tool_use_id"));
}

#[test]
fn gemini_preserves_signed_parts_and_keeps_credentials_out_of_urls() {
    let parts = json!([{"thought":true,"text":"plan","thoughtSignature":"sig-a"},
                    {"functionCall":{"name":"read","args":{},"id":"call-a"},"thoughtSignature":"sig-b"}]);
    let reply = |parts: Value| {
        sse(&[json!({"candidates":[{"content":{"parts":parts},"finishReason":"STOP"}]})])
    };
    let (url, s) = serve(vec![reply(parts.clone()), reply(json!([{"text":"done"}]))]);
    let mut c = choice(Provider::Gemini, &url);
    c.model = "models/gemini-fixture".into();
    let (chat, rx) = start(c);
    chat.say("ask");
    assert!(matches!(receive(&rx), Event::Reasoning(_)));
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
    let result = &req[1].body["contents"][2]["parts"][0]["functionResponse"];
    assert_eq!(result["id"], "call-a");
    assert_eq!(result["parts"][0]["inlineData"]["data"], "AQID");
}

#[test]
fn responses_pairs_multiple_calls_with_images_and_never_duplicates_final_text() {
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
    let req = s.join().unwrap();
    let input = &req[1].body["input"];
    for (idx, id) in ["a", "b"].iter().enumerate() {
        assert_eq!(input[idx + 1]["call_id"], *id);
        let out = &input[idx + 3];
        assert_eq!(out["call_id"], *id);
        assert_eq!(out["output"][0]["text"], json!({"p":idx+1}).to_string());
        assert_eq!(out["output"][1]["image_url"], "data:image/png;base64,AQID");
    }
}

fn call() -> String {
    sse(&[
        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}),
    ]) + DONE
}

#[test]
fn compact_or_shorten_preserves_the_latest_turn() {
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
        assert!(matches!(receive(&rx), Event::Compacting));
        assert!(matches!(
            (success, receive(&rx)),
            (true, Event::Compacted) | (false, Event::Shortened)
        ));
        text(&rx, "new answer");
        done(&rx);
        let req = s.join().unwrap();
        assert_eq!(req[3].body["stream"], false);
        let outgoing = req[4].body.to_string();
        assert!(outgoing.contains("recent question") && outgoing.contains("new question"));
        assert!(!outgoing.contains("AQID"));
        assert!(outgoing.contains(if success { "summary" } else { "left out" }));
    }
}

#[test]
fn context_failure_retries_once_and_stopped_calls_have_a_result() {
    let too_long = json_reply(400, json!({"error":"too many tokens"}));
    let (url, s) = serve(vec![call(), answer("old"), too_long.clone(), too_long]);
    let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
    chat.say("first");
    chat.results(results(&rx));
    text(&rx, "old");
    done(&rx);
    chat.say("second");
    assert!(matches!(receive(&rx), Event::Shortened));
    assert!(matches!(
        receive(&rx),
        Event::Failed(Problem::ContextTooSmall)
    ));
    let req = s.join().unwrap();
    assert!(req[3].body.to_string().contains("left out"));
    for stop in [true, false] {
        let (url, s) = serve(vec![call(), answer("new")]);
        let (chat, rx) = start(choice(Provider::OpenAiCompatible, &url));
        chat.say("first");
        let late = results(&rx);
        if stop {
            chat.stop();
            assert!(matches!(receive(&rx), Event::Stopped));
        }
        chat.say("continue");
        chat.results(late);
        text(&rx, "new");
        done(&rx);
        let req = s.join().unwrap();
        assert!(req[1].body.to_string().contains("The user stopped this."));
        assert!(!req[1].body.to_string().contains("AQID"));
    }
}

#[test]
fn paginated_models_escape_cursors_and_keep_chat_models() {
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
    let models = list(Provider::Anthropic, Some("key"), Some(&url)).unwrap();
    assert_eq!(models[0].id, "newer");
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
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "gemini-test");
    assert_eq!(
        s.join().unwrap()[1].path,
        "/v1beta/models?pageToken=a%2Bb%3D"
    );
}

#[test]
fn refusal_and_provider_errors_stop_before_tools() {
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
        let e = receive(&rx);
        assert!(matches!(&e,Event::Failed(p) if p==&problem), "{e:?}");
        s.join().unwrap();
    }
}

#[test]
fn cloud_trials_use_non_streaming_endpoints() {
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
            assert_eq!(req.body["stream"], false)
        }
        if provider == Provider::Anthropic {
            assert_eq!(req.body["max_tokens"], 8192)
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
fn compatible_indexed_calls_and_vision_settings() {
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
        for expected in ["a", "b"] {
            assert!(matches!(receive(&rx),Event::Reasoning(t) if t==expected));
        }
        let mut res = results(&rx);
        assert_eq!(res.len(), 2);
        chat.results(vec![res.pop().unwrap()]);
        chat.results(res);
        text(&rx, "finished");
        done(&rx);
        let req = s.join().unwrap();
        assert_eq!(req[0].body["stream_options"], json!({"include_usage": true}));
        let m = &req[1].body["messages"];
        assert_eq!(m[3]["tool_call_id"], "a");
        assert_eq!(m[4]["tool_call_id"], "b");
        assert_eq!(m.to_string().contains("data:image/png;base64,AQID"), vision);
        assert_eq!(m.to_string().contains("cannot see pictures"), !vision);
    }
}

#[test]
fn responses_ignores_trailing_done_only_after_completed() {
    let completed = sse(&[
        json!({"type":"response.output_text.delta","output_index":0,"delta":"ok"}),
        json!({"type":"response.completed","response":{"output":[]}}),
    ]) + DONE;
    let truncated = sse(&[json!({"type":"response.output_text.delta","output_index":0,"delta":"cut"})])
        + DONE;
    let (url, s) = serve(vec![completed, truncated]);
    let (chat, rx) = start(choice(Provider::OpenAi, &url));
    chat.say("first");
    text(&rx, "ok");
    done(&rx);
    chat.say("second");
    text(&rx, "cut");
    assert!(matches!(receive(&rx), Event::Failed(Problem::Other(_))));
    s.join().unwrap();
}

#[test]
fn responses_missing_event_type_never_completes_streaming_tool_call() {
    let malformed = sse(&[
        json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","id":"fc_1","status":"in_progress","call_id":"uncommitted","name":"read","arguments":""}}),
        json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_1","delta":"{\"page\":1}"}),
        json!({}),
    ]);
    let (url, s) = serve(vec![malformed]);
    let (chat, rx) = start(choice(Provider::OpenAi, &url));
    chat.say("test");
    assert!(matches!(receive(&rx), Event::Failed(Problem::Other(_))));
    s.join().unwrap();
}

#[test]
fn cross_origin_307_never_forwards_post_body() {
    let (target_url, target) = listen();
    target.set_nonblocking(true).unwrap();
    let (origin, s) = serve(vec![format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: {target_url}/must-not-receive\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )]);
    let (chat, rx) = start(choice(Provider::OpenAi, &origin));
    chat.say("private-student-work");
    assert!(matches!(receive(&rx), Event::Failed(_)));
    let req = s.join().unwrap().remove(0);
    assert!(req.body.to_string().contains("private-student-work"));
    assert!(matches!(
        target.accept(),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
    ));
}
