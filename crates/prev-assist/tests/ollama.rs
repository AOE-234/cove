//! Live local Ollama smoke tests (ignored by default; run with `PREV_ASSIST_MODEL=...`).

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

fn tools() -> Vec<ToolSpec> {
    let words = "Changes the open document in a way that has nothing to do with counting \
        its pages, and is described at length, as prev's tools are. "
        .repeat(8);
    std::iter::once(ToolSpec {
        name: "page_count".into(),
        description: "Gives the number of pages of the open document.".into(),
        schema: json!({ "type": "object", "properties": {} }),
    })
    .chain((0..45).map(|n| ToolSpec {
        name: format!("other_tool_{n}"),
        description: words.clone(),
        schema: json!({
            "type": "object",
            "properties": {
                "window": { "type": "integer", "description": "The window to act on." },
                "page": { "type": "integer", "description": "The page, counting from 1." },
            },
        }),
    }))
    .collect()
}

#[test]
#[ignore = "needs a local Ollama"]
fn a_local_model_calls_a_tool_and_answers() {
    let model = std::env::var("PREV_ASSIST_MODEL").unwrap_or_else(|_| "qwen3.8".into());
    let (tx, rx) = mpsc::channel();
    let chat = Chat::start(
        ModelChoice {
            provider: Provider::Ollama,
            model,
            address: None,
            context: None,
            vision: None,
        },
        None,
        "You help with documents in prev. Use the tools to answer.".into(),
        tools(),
        move |e| {
            let _ = tx.send(e);
        },
    )
    .unwrap();
    chat.say("How many pages does the open document have? Answer with the number.");
    let (mut called, mut reply, mut thought) = (false, String::new(), String::new());
    loop {
        match rx.recv_timeout(Duration::from_secs(300)).unwrap() {
            Event::Text(t) => reply.push_str(&t),
            Event::Reasoning(t) => thought.push_str(&t),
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
    eprintln!("thought {} characters", thought.len());
    assert!(
        called && reply.contains("12"),
        "called={called} reply={reply}"
    );
}

#[test]
#[ignore = "needs a local Ollama"]
fn local_models_are_found_with_what_they_can_do() {
    let address = prev_assist::find_server(Provider::Ollama, None).expect("Ollama is running");
    let models = prev_assist::list(Provider::Ollama, None, Some(&address)).unwrap();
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
