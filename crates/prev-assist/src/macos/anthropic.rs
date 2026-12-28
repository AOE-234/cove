use super::*;
use std::collections::BTreeMap;
use stream::{Cut, invalid};

fn max_tokens(model: &str) -> u64 {
    const LARGE: [&str; 14] = [
        "claude-fable-5-2",
        "claude-fable-5-1",
        "claude-fable-5",
        "claude-opus-5-6",
        "claude-opus-5-5",
        "claude-opus-5",
        "claude-sonnet-5-6",
        "claude-sonnet-5-5",
        "claude-sonnet-5",
        "claude-haiku-5-5",
        "claude-opus-4-8",
        "claude-opus-4-7",
        "claude-opus-4-6",
        "claude-sonnet-4-6",
    ];
    if LARGE.iter().any(|id| {
        model
            .strip_prefix(id)
            .is_some_and(|s| s.is_empty() || s.starts_with("-20"))
    }) {
        128_000
    } else if model.starts_with("claude-opus-4")
        || model.starts_with("claude-sonnet-4")
        || model.starts_with("claude-haiku-4-5")
    {
        64_000
    } else {
        ANTHROPIC_REPLY
    }
}

fn image_block(encoded: &str) -> Value {
    json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":encoded}})
}

/// This provider refuses a whole conversation over one text that is empty or blank.
fn text_block(text: &str) -> Option<Value> {
    (!text.trim().is_empty()).then(|| json!({"type":"text","text":text}))
}

fn result(block: &ResultBlock) -> Value {
    let content: Vec<_> = block
        .content
        .iter()
        .filter_map(|p| match p {
            Content::Text(text) => text_block(text),
            Content::Png(bytes) => Some(image_block(bytes)),
        })
        .collect();
    json!({"type":"tool_result","tool_use_id":block.call.id,"is_error":block.failed,"content":content})
}

pub(super) fn request(chat: &Conversation, history: &[Message]) -> (String, Value) {
    let messages: Vec<_> = history
        .iter()
        .filter_map(|message| match message {
            Message::User(text, images) if images.is_empty() => {
                Some(json!({"role":"user","content":text}))
            }
            Message::User(text, images) => {
                let mut content = vec![json!({"type":"text","text":text})];
                content.extend(images.iter().map(|png| image_block(png)));
                Some(json!({"role":"user","content":content}))
            }
            Message::Results(results) => Some(
                json!({"role":"user","content":results.iter().map(result).collect::<Vec<_>>()}),
            ),
            Message::Assistant(parts) => {
                let content: Vec<_> = parts
                    .iter()
                    .filter_map(|p| match p {
                        Part::Text(text) => text_block(text),
                        Part::Signed(v) => Some(v.clone()),
                        Part::Call(c) => {
                            Some(json!({"type":"tool_use","id":c.id,"name":c.name,"input":c.args}))
                        }
                        Part::Reasoning(_) => None,
                    })
                    .collect();
                (!content.is_empty()).then(|| json!({"role":"assistant","content":content}))
            }
        })
        .collect();
    let mut body = json!({
        "messages": messages,
        "cache_control": {"type": "ephemeral"},
        "max_tokens": max_tokens(chat.choice.model.trim()),
    });
    if !chat.instructions.is_empty() {
        body["system"] = json!(chat.instructions);
    }
    if !chat.tools.is_empty() {
        body["tools"] = chat
            .tools
            .iter()
            .map(|t| json!({"name":t.name,"description":t.description,"input_schema":t.schema}))
            .collect();
    }
    ("/v1/messages".into(), body)
}

#[derive(Default)]
pub(super) struct Blocks(BTreeMap<u64, (Value, String)>);

fn append(field: &mut Value, delta: &Value) -> Result<(), Problem> {
    let s = delta.as_str().ok_or_else(invalid)?;
    if field.is_null() {
        *field = json!("");
    }
    let Value::String(text) = field else {
        return Err(invalid());
    };
    text.push_str(s);
    Ok(())
}

fn block(mut v: Value, args: String, r: &mut Reply) -> Result<(), Problem> {
    match v["type"].as_str() {
        Some("thinking" | "redacted_thinking") => r.parts.push(Part::Signed(v)),
        Some("tool_use") => {
            let args = if args.is_empty() {
                v["input"].take()
            } else {
                // A reply cut off here is known only by its stop reason, which
                // comes later. `finish` refuses the call either way.
                serde_json::from_str(&args).unwrap_or_default()
            };
            r.parts.push(Part::Call(Call {
                gemini_part: None,
                id: v["id"].as_str().unwrap_or_default().into(),
                name: v["name"].as_str().ok_or_else(invalid)?.into(),
                args,
            }));
        }
        _ => {}
    }
    Ok(())
}

impl Blocks {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn read(
        &mut self,
        v: &Value,
        streaming: bool,
        r: &mut Reply,
        emit: &dyn Fn(Event),
    ) -> Result<(), Problem> {
        let index = v["index"].as_u64().unwrap_or(0);
        let delta = &v["delta"];
        match v["stop_reason"].as_str().or(delta["stop_reason"].as_str()) {
            Some("refusal") => return Err(Problem::Refused),
            Some("max_tokens") => r.cut = Some(Cut::Length),
            Some("model_context_window_exceeded") => r.cut = Some(Cut::Context),
            _ => {}
        }
        let u = if v["type"] == "message_start" {
            &v["message"]["usage"]
        } else {
            &v["usage"]
        };
        r.usage.merge(
            u["input_tokens"].as_u64(),
            u["cache_read_input_tokens"].as_u64(),
            u["cache_creation_input_tokens"].as_u64(),
            u["output_tokens"].as_u64(),
        );
        match v["type"].as_str() {
            Some("content_block_start") => {
                let b = &v["content_block"];
                r.push(&b["text"], false, emit);
                if let Some(s) = b["thinking"].as_str().filter(|s| !s.is_empty()) {
                    emit(Event::Reasoning(s.into()));
                }
                if self.0.insert(index, (b.clone(), String::new())).is_some() {
                    return Err(invalid());
                }
            }
            Some("content_block_delta") => {
                let (b, args) = self.0.get_mut(&index).ok_or_else(invalid)?;
                match delta["type"].as_str() {
                    Some("text_delta") => r.push(&delta["text"], false, emit),
                    Some("thinking_delta") => {
                        append(&mut b["thinking"], &delta["thinking"])?;
                        emit(Event::Reasoning(
                            delta["thinking"].as_str().unwrap_or_default().into(),
                        ));
                    }
                    Some("signature_delta") => append(&mut b["signature"], &delta["signature"])?,
                    Some("input_json_delta") => {
                        args.push_str(delta["partial_json"].as_str().ok_or_else(invalid)?);
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                let (b, args) = self.0.remove(&index).ok_or_else(invalid)?;
                block(b, args, r)?;
            }
            Some("message_stop") => r.done = true,
            _ if !streaming && v["content"].is_array() => {
                for b in v["content"].as_array().unwrap() {
                    r.push(&b["text"], false, emit);
                    block(b.clone(), String::new(), r)?;
                }
                r.done = true;
            }
            _ => {}
        }
        Ok(())
    }
}

#[test]
fn current_models_may_write_their_longest_reply() {
    for model in [
        "claude-fable-5-2",
        "claude-fable-5-2-20261201",
        "claude-opus-5-6",
        "claude-sonnet-5-6",
        "claude-haiku-5-5",
        // The one Settings suggests must never fall back to the short limit.
        example_model(Provider::Anthropic),
    ] {
        assert_eq!(max_tokens(model), 128_000, "{model}");
    }
    assert_eq!(max_tokens("claude-fable-5-21"), ANTHROPIC_REPLY);
}
