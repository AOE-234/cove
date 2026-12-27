//! Responses API. output_index identifies an item while streaming.
//! Only call_id (never the response item's id) pairs a result with its call.
use super::*;
use std::collections::{BTreeMap, HashSet};
use stream::{Cut, Pending, finish_pending, invalid};

fn output(b: &ResultBlock) -> Value {
    let content = if b.content.iter().all(|c| matches!(c, Content::Text(_))) {
        json!(b.text())
    } else {
        b.content
            .iter()
            .map(|c| match c {
                Content::Text(text) => json!({"type":"input_text","text":text}),
                Content::Png(data) => json!({"type":"input_image","image_url":png_url(data)}),
            })
            .collect()
    };
    json!({"type":"function_call_output","call_id":b.call.id,"output":content})
}

pub(super) fn request(chat: &Conversation, history: &[Message]) -> (String, Value) {
    let mut input = vec![];
    for m in history {
        match m {
            Message::User(text, images) => {
                let mut content = vec![json!({"type":"input_text","text":text})];
                content.extend(
                    images
                        .iter()
                        .map(|png| json!({"type":"input_image","image_url":png_url(png)})),
                );
                input.push(json!({"role":"user","content":content}));
            }
            Message::Results(results) => input.extend(results.iter().map(output)),
            Message::Assistant(parts) => {
                for part in parts {
                    match part {
                        Part::Text(text) => input.push(json!({
                            "type":"message","role":"assistant","status":"completed",
                            "content":[{"type":"output_text","text":text,"annotations":[]}]
                        })),
                        Part::Call(c) => input.push(json!({
                            "type":"function_call","call_id":c.id,
                            "name":c.name,"arguments":c.args.to_string()
                        })),
                        Part::Signed(item) => input.push(item.clone()),
                        Part::Reasoning(_) => {}
                    }
                }
            }
        }
    }
    let mut body = json!({"input":input});
    if !chat.instructions.is_empty() {
        body["instructions"] = json!(chat.instructions);
    }
    if !chat.tools.is_empty() {
        body["tools"] = chat
            .tools
            .iter()
            .map(|t| {
                let mut tool = t.function();
                tool["type"] = json!("function");
                tool
            })
            .collect();
    }
    ("/responses".into(), body)
}

#[derive(Default)]
pub(super) struct Items {
    calls: BTreeMap<u64, Pending>,
    streamed: HashSet<u64>,
    finished: HashSet<u64>,
}

impl Items {
    fn item(
        &mut self,
        index: u64,
        item: &Value,
        done: bool,
        r: &mut Reply,
        emit: &dyn Fn(Event),
    ) -> Result<(), Problem> {
        if self.finished.contains(&index) {
            return Ok(());
        }
        if done {
            self.finished.insert(index);
        }
        match item["type"].as_str() {
            Some("function_call") => {
                let c = self.calls.entry(index).or_default();
                if let Some(s) = item["call_id"].as_str() {
                    c.id = s.into();
                }
                if let Some(s) = item["name"].as_str() {
                    c.name = s.into();
                }
                if let Some(s) = item["arguments"].as_str().filter(|s| !s.is_empty()) {
                    c.args = s.into();
                }
            }
            Some("message") if done => {
                for content in item["content"].as_array().into_iter().flatten() {
                    if content["type"] == "refusal" {
                        return Err(Problem::Refused);
                    }
                    if !self.streamed.contains(&index) {
                        r.push(&content["text"], false, emit);
                    }
                }
            }
            Some("reasoning") if done => {
                if !self.streamed.contains(&index) {
                    for part in item["summary"].as_array().into_iter().flatten() {
                        if let Some(s) = part["text"].as_str() {
                            emit(Event::Reasoning(s.into()));
                        }
                    }
                }
                r.parts.push(Part::Signed(item.clone()));
            }
            Some("refusal") => return Err(Problem::Refused),
            _ => {}
        }
        Ok(())
    }

    fn finish_response(
        &mut self,
        response: &Value,
        r: &mut Reply,
        emit: &dyn Fn(Event),
    ) -> Result<(), Problem> {
        if response["status"] == "failed" {
            return Err(invalid());
        }
        if response["status"] == "incomplete" {
            r.cut = match response["incomplete_details"]["reason"].as_str() {
                Some("max_output_tokens") => Some(Cut::Length),
                Some("content_filter") => return Err(Problem::Refused),
                _ => return Err(invalid()),
            };
        }
        for (idx, item) in response["output"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            self.item(idx as u64, item, true, r, emit)?;
        }
        let u = &response["usage"];
        r.usage.merge(
            u["input_tokens"].as_u64(),
            u["input_tokens_details"]["cached_tokens"].as_u64(),
            None,
            u["output_tokens"].as_u64(),
        );
        r.done = true;
        Ok(())
    }

    pub fn read(
        &mut self,
        v: &Value,
        streaming: bool,
        r: &mut Reply,
        emit: &dyn Fn(Event),
    ) -> Result<(), Problem> {
        let i = v["output_index"].as_u64().unwrap_or_default();
        let kind = v["type"].as_str().unwrap_or_default();
        match kind {
            "response.output_text.delta"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning_text.delta" => {
                self.streamed.insert(i);
                r.push(&v["delta"], kind != "response.output_text.delta", emit);
            }
            "response.refusal.delta" | "response.refusal.done" => return Err(Problem::Refused),
            "response.output_item.added" | "response.output_item.done" => {
                self.item(i, &v["item"], kind.ends_with(".done"), r, emit)?;
            }
            "response.function_call_arguments.delta" | "response.function_call_arguments.done" => {
                let c = self.calls.entry(i).or_default();
                if let Some(id) = v["call_id"].as_str() {
                    c.id = id.into();
                }
                if let Some(name) = v["name"].as_str() {
                    c.name = name.into();
                }
                if let Some(s) = v["arguments"].as_str() {
                    c.args = s.into();
                } else if let Some(s) = v["delta"].as_str() {
                    c.args.push_str(s);
                }
            }
            "response.completed" | "response.incomplete" => {
                self.finish_response(v.get("response").unwrap_or(v), r, emit)?;
            }
            "" if !streaming && (v["output"].is_array() || v["status"].is_string()) => {
                self.finish_response(v, r, emit)?;
            }
            _ => {}
        }
        Ok(())
    }

    pub fn finish(self, r: &mut Reply) -> Result<(), Problem> {
        finish_pending(self.calls, r)
    }
}
