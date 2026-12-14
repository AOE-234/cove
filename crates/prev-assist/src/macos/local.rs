//! Chat Completions and Ollama share a message shape but disagree on
//! argument encoding, image placement, and the end of a stream.
use super::*;
use std::collections::BTreeMap;
use stream::invalid;

fn assistant(parts: &[Part], ollama: bool) -> Value {
    let mut text = String::new();
    let mut reasoning = String::new();
    let mut calls = vec![];
    for part in parts {
        match part {
            Part::Text(t) => text.push_str(t),
            Part::Reasoning(t) => reasoning.push_str(t),
            Part::Call(c) => {
                let args = if ollama {
                    c.args.clone()
                } else {
                    json!(c.args.to_string())
                };
                let mut call =
                    json!({"type":"function","function":{"name":c.name,"arguments":args}});
                if !c.id.is_empty() {
                    call["id"] = json!(c.id)
                }
                calls.push(call);
            }
            Part::Signed(_) => {}
        }
    }
    let mut m = json!({"role":"assistant","content":text});
    if !reasoning.is_empty() {
        m[if ollama {
            "thinking"
        } else {
            "reasoning_content"
        }] = json!(reasoning)
    }
    if !calls.is_empty() {
        m["tool_calls"] = Value::Array(calls)
    }
    m
}

pub(super) fn request(chat: &Conversation, history: &[Message], stream: bool) -> (String, Value) {
    let ollama = chat.choice.provider == Provider::Ollama;
    let mut messages = vec![];
    if !chat.instructions.is_empty() {
        messages.push(json!({"role":"system","content":chat.instructions}));
    }
    for m in history {
        match m {
            Message::User(text, images) => {
                let images: Vec<_> = images.iter().map(|png| STANDARD.encode(png)).collect();
                if images.is_empty() {
                    messages.push(json!({"role":"user","content":text}));
                } else if ollama {
                    messages.push(json!({"role":"user","content":text,"images":images}));
                } else {
                    let mut content = vec![json!({"type":"text","text":text})];
                    content.extend(images.iter().map(|s| json!({"type":"image_url","image_url":{"url":format!("data:image/png;base64,{s}")}})));
                    messages.push(json!({"role":"user","content":content}));
                }
            }
            Message::Assistant(parts) => messages.push(assistant(parts, ollama)),
            Message::Results(blocks) => {
                let mut images = vec![];
                for b in blocks {
                    for p in &b.content {
                        if let Content::Png(bytes) = p {
                            images.push(STANDARD.encode(bytes))
                        }
                    }
                    let mut result = json!({"role":"tool","content":b.text()});
                    if ollama {
                        result["tool_name"] = json!(b.call.name)
                    } else {
                        result["tool_call_id"] = json!(b.call.id)
                    }
                    messages.push(result);
                }
                if !images.is_empty() {
                    let label = "The pictures the tools gave:";
                    if ollama {
                        messages.push(json!({"role":"user","content":label,"images":images}));
                    } else {
                        let mut content = vec![json!({"type":"text","text":label})];
                        content.extend(images.iter().map(|s| {
                            json!({
                                "type": "image_url",
                                "image_url": {"url":format!("data:image/png;base64,{s}")}
                            })
                        }));
                        messages.push(json!({"role":"user","content":content}));
                    }
                }
            }
        }
    }
    let mut body = json!({"messages":messages});
    if !chat.tools.is_empty() {
        body["tools"] = chat
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type":"function",
                    "function":t.function()
                })
            })
            .collect();
    }
    if !ollama && stream {
        body["stream_options"] = json!({"include_usage": true});
    }
    if let Some(options) = chat.choice.request_params() {
        body["options"] = options
    }
    (
        if ollama {
            "/api/chat"
        } else {
            "/chat/completions"
        }
        .into(),
        body,
    )
}

pub(super) fn ollama(v: &Value, r: &mut Reply, emit: &dyn Fn(Event)) -> Result<(), Problem> {
    let m = &v["message"];
    r.push(&m["thinking"], true, emit);
    r.push(&m["content"], false, emit);
    for tool in m["tool_calls"].as_array().into_iter().flatten() {
        let f = &tool["function"];
        r.parts.push(Part::Call(Call {
            gemini_part: None,
            id: tool["id"].as_str().unwrap_or_default().into(),
            name: f["name"].as_str().ok_or_else(invalid)?.into(),
            args: f["arguments"].clone(),
        }));
    }
    if v["done"] == true {
        r.done = true;
        r.usage.input = v["prompt_eval_count"].as_u64();
        r.usage.output = v["eval_count"].as_u64();
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Pending {
    pub id: String,
    pub name: String,
    pub args: String,
}
impl Pending {
    pub fn finish(self) -> Result<Part, Problem> {
        let id = self.id;
        let args = if self.args.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&self.args).map_err(|_| invalid())?
        };
        Ok(Part::Call(Call {
            gemini_part: None,
            id,
            name: self.name,
            args,
        }))
    }
}

#[derive(Default)]
pub(super) struct Calls(BTreeMap<u64, Pending>);
impl Calls {
    pub fn read(
        &mut self,
        v: &Value,
        streaming: bool,
        r: &mut Reply,
        emit: &dyn Fn(Event),
    ) -> Result<(), Problem> {
        let choice = &v["choices"][0];
        let u = &v["usage"];
        r.usage.input = u["prompt_tokens"].as_u64().or(r.usage.input);
        r.usage.cached = u["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .or(r.usage.cached);
        r.usage.output = u["completion_tokens"].as_u64().or(r.usage.output);
        let m = if streaming {
            &choice["delta"]
        } else {
            choice.get("delta").unwrap_or(&choice["message"])
        };
        if choice["finish_reason"] == "content_filter" || m["refusal"].is_string() {
            return Err(Problem::Refused);
        }
        r.push(
            m.get("reasoning_content")
                .filter(|s| s.is_string())
                .unwrap_or(&m["reasoning"]),
            true,
            emit,
        );
        r.push(&m["content"], false, emit);
        for (pos, t) in m["tool_calls"].as_array().into_iter().flatten().enumerate() {
            let i = t["index"].as_u64().unwrap_or(pos as u64);
            let call = self.0.entry(i).or_default();
            if let Some(id) = t["id"].as_str() {
                call.id.push_str(id)
            }
            let f = &t["function"];
            if let Some(name) = f["name"].as_str() {
                call.name.push_str(name)
            }
            if let Some(s) = f["arguments"].as_str() {
                call.args.push_str(s)
            } else if f["arguments"].is_object() {
                call.args = f["arguments"].to_string()
            }
        }
        if choice["finish_reason"].is_string() || (!streaming && choice["message"].is_object()) {
            if choice["finish_reason"] == "length" && !self.0.is_empty() {
                return Err(invalid());
            }
            r.done = true;
        }
        Ok(())
    }
    pub fn finish(self, r: &mut Reply) -> Result<(), Problem> {
        for c in self.0.into_values() {
            r.parts.push(c.finish()?)
        }
        Ok(())
    }
}
