//! Recorded streaming playback for every assistant provider without API keys.

use prev_assist::{
    Chat, Content, Event, ModelChoice, Problem, Provider, ToolCall, ToolResult, ToolSpec,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

enum Reply {
    Stream(String),
    Json(Value),
    Failure(u16, &'static str),
}

#[derive(Debug, Clone)]
struct Request {
    path: String,
    body: Value,
}

fn serve(replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<Request>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let taken = Arc::new(Mutex::new(Vec::new()));
    let log = taken.clone();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = header.split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            log.lock().unwrap().push(Request {
                path,
                body: serde_json::from_slice(&body).unwrap_or(Value::Null),
            });
            let (status, kind, text) = match replies.next() {
                Some(Reply::Stream(events)) => (200, "text/event-stream", events),
                Some(Reply::Json(v)) => (200, "application/json", v.to_string()),
                Some(Reply::Failure(s, b)) => (s, "application/json", b.to_owned()),
                None => (500, "application/json", "{}".to_owned()),
            };
            let reply = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    (address, taken)
}

fn events(list: &[(&str, Value)]) -> String {
    list.iter().fold(String::new(), |mut out, (name, data)| {
        if !name.is_empty() {
            out.push_str(&format!("event: {name}\n"));
        }
        out.push_str(&format!("data: {data}\n\n"));
        out
    })
}

struct Heard {
    calls: Vec<ToolCall>,
    reasoning: String,
    reply: String,
    requests: Vec<Request>,
}

fn chat(provider: Provider, model: &str, replies: Vec<Reply>) -> Heard {
    let (addr, requests) = serve(replies);
    let address = match provider {
        Provider::OpenAi | Provider::OpenAiCompatible => format!("{addr}/v1"),
        _ => addr,
    };
    let (tx, rx) = mpsc::channel();
    let chat = Chat::start(
        ModelChoice {
            provider,
            model: model.to_owned(),
            address: Some(address),
            context: None,
            vision: None,
        },
        Some("test-key".to_owned()),
        "You help with documents.".to_owned(),
        vec![ToolSpec {
            name: "page_count".to_owned(),
            description: "Gives the number of pages of the open document.".to_owned(),
            schema: json!({ "type": "object", "properties": { "window": { "type": "integer" } } }),
        }],
        move |event| {
            let _ = tx.send(event);
        },
    )
    .unwrap();
    chat.say("How many pages?");
    let mut heard = Heard {
        calls: vec![],
        reasoning: String::new(),
        reply: String::new(),
        requests: vec![],
    };
    loop {
        match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Text(t) => heard.reply.push_str(&t),
            Event::Reasoning(t) => heard.reasoning.push_str(&t),
            Event::ToolCalls(calls) => {
                chat.results(
                    calls
                        .iter()
                        .map(|c| ToolResult {
                            id: c.id.clone(),
                            content: vec![Content::Text("12".into())],
                            failed: false,
                        })
                        .collect(),
                );
                heard.calls.extend(calls);
            }
            Event::Done => break,
            other => panic!("{other:?}"),
        }
    }
    heard.requests = requests.lock().unwrap().clone();
    heard
}

fn anthropic_turns() -> Vec<Reply> {
    let start = |id: &str| {
        (
            "message_start",
            json!({ "type": "message_start", "message": { "id": id, "type": "message", "role": "assistant", "model": "claude-test", "content": [], "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 10, "output_tokens": 1 } } }),
        )
    };
    let stop = |reason: &str| {
        [
            (
                "message_delta",
                json!({ "type": "message_delta", "delta": { "stop_reason": reason, "stop_sequence": null }, "usage": { "output_tokens": 20 } }),
            ),
            ("message_stop", json!({ "type": "message_stop" })),
        ]
    };
    let mut asks = vec![
        start("msg_1"),
        (
            "content_block_start",
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }),
        ),
        (
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "Counting the pages." } }),
        ),
        (
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "c2lnbmVk" } }),
        ),
        (
            "content_block_stop",
            json!({ "type": "content_block_stop", "index": 0 }),
        ),
        (
            "content_block_start",
            json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "toolu_01", "name": "page_count", "input": {} } }),
        ),
        (
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{\"window\": 1}" } }),
        ),
        (
            "content_block_stop",
            json!({ "type": "content_block_stop", "index": 1 }),
        ),
    ];
    asks.extend(stop("tool_use"));
    let mut answers = vec![
        start("msg_2"),
        (
            "content_block_start",
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        ),
        (
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "It has " } }),
        ),
        (
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "12 pages." } }),
        ),
        (
            "content_block_stop",
            json!({ "type": "content_block_stop", "index": 0 }),
        ),
    ];
    answers.extend(stop("end_turn"));
    vec![
        Reply::Stream(events(&asks)),
        Reply::Stream(events(&answers)),
    ]
}

fn openai_turns(model: &str) -> Vec<Reply> {
    let chunk = |delta: Value, finish: Value| {
        (
            "",
            json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": model, "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] }),
        )
    };
    let asks = events(&[
        chunk(
            json!({ "role": "assistant", "content": null, "tool_calls": [{ "index": 0, "id": "call_01", "type": "function", "function": { "name": "page_count", "arguments": "" } }] }),
            Value::Null,
        ),
        chunk(
            json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "{\"window\":1}" } }] }),
            Value::Null,
        ),
        chunk(json!({}), json!("tool_calls")),
    ]) + "data: [DONE]\n\n";
    let answers = events(&[
        chunk(
            json!({ "role": "assistant", "content": "It has " }),
            Value::Null,
        ),
        chunk(json!({ "content": "12 pages." }), Value::Null),
        chunk(json!({}), json!("stop")),
    ]) + "data: [DONE]\n\n";
    vec![Reply::Stream(asks), Reply::Stream(answers)]
}

fn gemini_turns() -> Vec<Reply> {
    let chunk = |parts: Value, finish: Option<&str>| {
        let mut c = json!({ "content": { "parts": parts, "role": "model" }, "index": 0 });
        if let Some(f) = finish {
            c["finishReason"] = json!(f);
        }
        (
            "",
            json!({ "candidates": [c], "usageMetadata": { "promptTokenCount": 10, "candidatesTokenCount": 5, "totalTokenCount": 15 }, "modelVersion": "gemini-test" }),
        )
    };
    vec![
        Reply::Stream(events(&[
            chunk(
                json!([{ "text": "Counting the pages.", "thought": true }]),
                None,
            ),
            chunk(
                json!([{ "functionCall": { "name": "page_count", "args": { "window": 1 } } }]),
                Some("STOP"),
            ),
        ])),
        Reply::Stream(events(&[
            chunk(json!([{ "text": "It has " }]), None),
            chunk(json!([{ "text": "12 pages." }]), Some("STOP")),
        ])),
    ]
}

fn responses_turns() -> Vec<Reply> {
    let completed = |seq: u64| {
        (
            "response.completed",
            json!({ "type": "response.completed", "sequence_number": seq, "response": { "id": "resp_1", "object": "response", "created_at": 0, "status": "completed", "error": null, "incomplete_details": null, "instructions": null, "max_output_tokens": null, "model": "gpt-test", "usage": null, "output": [], "tools": [] } }),
        )
    };
    vec![
        Reply::Stream(events(&[
            (
                "response.output_item.done",
                json!({ "type": "response.output_item.done", "output_index": 0, "sequence_number": 1, "item": { "type": "function_call", "id": "fc_01", "call_id": "call_01", "name": "page_count", "arguments": "{\"window\":1}", "status": "completed" } }),
            ),
            completed(2),
        ])),
        Reply::Stream(events(&[
            (
                "response.output_text.delta",
                json!({ "type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "sequence_number": 1, "delta": "It has " }),
            ),
            (
                "response.output_text.delta",
                json!({ "type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "sequence_number": 2, "delta": "12 pages." }),
            ),
            completed(3),
        ])),
    ]
}

#[test]
fn all_providers_call_tools_and_stream_answers() {
    for (provider, model, turns, call_id, path_part, reasoning) in [
        (
            Provider::Anthropic,
            "claude-test",
            anthropic_turns(),
            "toolu_01",
            "/v1/messages",
            "Counting the pages.",
        ),
        (
            Provider::OpenAi,
            "gpt-test",
            responses_turns(),
            "call_01",
            "/v1/responses",
            "",
        ),
        (
            Provider::OpenAiCompatible,
            "local-model",
            openai_turns("local-model"),
            "call_01",
            "/v1/chat/completions",
            "",
        ),
        (
            Provider::Gemini,
            "gemini-test",
            gemini_turns(),
            "page_count",
            "/models/gemini-test:streamGenerateContent",
            "Counting the pages.",
        ),
    ] {
        let heard = chat(provider, model, turns);
        assert_eq!(heard.requests.len(), 2, "{provider:?}");
        let (first, second) = (
            heard.requests[0].body.to_string(),
            heard.requests[1].body.to_string(),
        );
        assert!(
            first.contains("page_count") && first.contains("How many pages?"),
            "{provider:?}"
        );
        assert!(
            heard.calls.len() == 1
                && heard.calls[0].name == "page_count"
                && heard.calls[0].arguments == json!({ "window": 1 })
        );
        assert!(
            second.contains("12") && second.contains(call_id),
            "{provider:?}: {second}"
        );
        assert_eq!(
            (heard.reply.as_str(), heard.reasoning.as_str()),
            ("It has 12 pages.", reasoning)
        );
        assert!(
            heard.requests[0].path.contains(path_part),
            "{provider:?}: {}",
            heard.requests[0].path
        );
        if provider == Provider::Anthropic {
            assert!(heard.requests[0].body["max_tokens"].is_u64() && second.contains("c2lnbmVk"));
        }
    }
}

#[test]
fn rejected_keys_and_model_listing_across_providers() {
    for provider in [Provider::Anthropic, Provider::OpenAi, Provider::Gemini] {
        let (addr, _) = serve(vec![Reply::Failure(
            401,
            r#"{"error":{"message":"invalid x-api-key"}}"#,
        )]);
        let address = if provider == Provider::OpenAi {
            format!("{addr}/v1")
        } else {
            addr
        };
        let choice = ModelChoice {
            provider,
            model: "test-model".into(),
            address: Some(address),
            context: None,
            vision: None,
        };
        assert_eq!(
            prev_assist::test(&choice, Some("bad-key")),
            Err(Problem::Key),
            "{provider:?}"
        );
    }

    let (addr, _) = serve(vec![Reply::Json(json!({
        "data": [
            { "id": "claude-sonnet-5-5", "display_name": "Test Model A", "type": "model", "created_at": "2026-08-01T00:00:00Z" },
            { "id": "claude-haiku-4-5", "display_name": "Test Model B", "type": "model", "created_at": "2025-10-01T00:00:00Z" },
        ],
        "has_more": false, "first_id": "claude-sonnet-5-5", "last_id": "claude-haiku-4-5",
    }))]);
    let models = prev_assist::list(Provider::Anthropic, Some("key"), Some(&addr)).unwrap();
    assert_eq!(
        models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["Test Model A", "Test Model B"]
    );
    assert!(models[0].recommended);

    let (addr, _) = serve(vec![Reply::Json(json!({
        "object": "list",
        "data": [
            { "id": "gpt-5.6", "object": "model", "created": 20, "owned_by": "openai" },
            { "id": "text-embedding-3-large", "object": "model", "created": 30, "owned_by": "openai" },
            { "id": "gpt-image-2", "object": "model", "created": 40, "owned_by": "openai" },
            { "id": "gpt-5-mini", "object": "model", "created": 10, "owned_by": "openai" },
        ],
    }))]);
    let models =
        prev_assist::list(Provider::OpenAi, Some("key"), Some(&format!("{addr}/v1"))).unwrap();
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["gpt-5.6", "gpt-5-mini"]
    );

    let (addr, _) = serve(vec![Reply::Json(json!({
        "models": [
            { "name": "models/gemini-3-flash-preview", "displayName": "Gemini 3 Flash", "supportedGenerationMethods": ["generateContent"] },
            { "name": "models/gemini-embedding-001", "displayName": "Gemini Embedding", "supportedGenerationMethods": ["embedContent"] },
        ],
    }))]);
    let models = prev_assist::list(Provider::Gemini, Some("key"), Some(&addr)).unwrap();
    assert!(
        models.len() == 1
            && models[0].id == "gemini-3-flash-preview"
            && models[0].name == "Gemini 3 Flash"
    );
}
