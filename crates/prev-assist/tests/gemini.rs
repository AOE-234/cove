//! Live Google Gemini smoke tests (ignored by default; run with `PREV_ASSIST_GEMINI_KEY=...`).

use prev_assist::{Chat, Content, Event, ModelChoice, Provider, ToolResult, ToolSpec};
use serde_json::json;
use std::sync::mpsc;
use std::time::Duration;

const PIXEL: [u8; 69] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xff, 0xff, 0x3f,
    0x00, 0x05, 0xfe, 0x02, 0xfe, 0x0d, 0xef, 0x46, 0xb8, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

fn key() -> String {
    std::env::var("PREV_ASSIST_GEMINI_KEY").expect("PREV_ASSIST_GEMINI_KEY is set")
}

fn choice() -> ModelChoice {
    let model = std::env::var("PREV_ASSIST_MODEL").unwrap_or_else(|_| {
        prev_assist::list(Provider::Gemini, Some(&key()), None)
            .unwrap()
            .into_iter()
            .find(|m| m.recommended)
            .expect("a recommended model")
            .id
    });
    ModelChoice {
        provider: Provider::Gemini,
        model,
        address: None,
        context: None,
        vision: None,
    }
}

#[test]
#[ignore = "needs a Gemini key"]
fn gemini_models_are_listed_with_one_recommended() {
    let models = prev_assist::list(Provider::Gemini, Some(&key()), None).unwrap();
    for m in &models {
        eprintln!(
            "{} ({}): tools {:?}, vision {:?}, context {:?}{}",
            m.name,
            m.id,
            m.tools,
            m.vision,
            m.context,
            if m.recommended { ", recommended" } else { "" }
        );
    }
    assert!(!models.is_empty() && models[0].recommended);
}

#[test]
#[ignore = "needs a Gemini key"]
fn a_gemini_model_answers_the_check_add_makes() {
    prev_assist::test(&choice(), Some(&key())).unwrap();
}

#[test]
#[ignore = "needs a Gemini key"]
fn a_gemini_model_calls_a_tool_and_answers() {
    let (tx, rx) = mpsc::channel();
    let chat = Chat::start(
        choice(),
        Some(key()),
        "You help with documents in prev. Use the tools to answer.".into(),
        vec![ToolSpec {
            name: "page_count".into(),
            description: "Gives the number of pages of the open document.".into(),
            schema: json!({ "type": "object", "properties": {} }),
        }],
        move |e| {
            let _ = tx.send(e);
        },
    )
    .unwrap();
    chat.say("How many pages does the open document have? Answer with the number.");
    let (mut called, mut reply) = (false, String::new());
    loop {
        match rx.recv_timeout(Duration::from_secs(120)).unwrap() {
            Event::Text(t) => reply.push_str(&t),
            Event::Reasoning(_) => {}
            Event::ToolCalls(calls) => {
                assert!(calls.iter().all(|c| c.name == "page_count"), "{calls:?}");
                called = true;
                chat.results(
                    calls
                        .into_iter()
                        .map(|c| ToolResult {
                            id: c.id,
                            content: vec![Content::Text("12".into()), Content::Png(PIXEL.to_vec())],
                            failed: false,
                        })
                        .collect(),
                );
            }
            Event::Done => break,
            other => panic!("{other:?}"),
        }
    }
    assert!(
        called && reply.contains("12"),
        "called={called} reply={reply}"
    );
}
