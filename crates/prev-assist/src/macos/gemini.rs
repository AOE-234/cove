use super::*;
use stream::invalid;

fn call(part: &Value) -> Call {
    let v = &part["functionCall"];
    Call {
        gemini_part: Some(part.clone()),
        id: v["id"].as_str().unwrap_or_default().into(),
        name: v["name"].as_str().unwrap_or_default().into(),
        args: v.get("args").cloned().unwrap_or_else(|| json!({})),
    }
}
fn result(r: &ResultBlock) -> Value {
    let mut response =
        json!({"name":r.call.name,"response":{(if r.failed{"error"}else{"result"}):r.text()}});
    if r.call
        .gemini_part
        .as_ref()
        .is_none_or(|part| part["functionCall"]["id"].is_string())
    {
        response["id"] = json!(r.call.id)
    }
    let images: Vec<_> = r
        .content
        .iter()
        .filter_map(|p| match p {
            Content::Png(bytes) => {
                Some(json!({"inlineData":{"mimeType":"image/png","data":STANDARD.encode(bytes)}}))
            }
            _ => None,
        })
        .collect();
    if !images.is_empty() {
        response["parts"] = Value::Array(images)
    }
    json!({"functionResponse":response})
}
pub(super) fn request(chat: &Conversation, history: &[Message], stream: bool) -> (String, Value) {
    let model = client::encode(chat.choice.model.trim().trim_start_matches("models/"));
    let method = if stream {
        "streamGenerateContent?alt=sse"
    } else {
        "generateContent"
    };
    let contents: Vec<_> = history
        .iter()
        .map(|m| match m {
            Message::User(s, images) => {
                let mut parts = vec![json!({"text":s})];
                parts.extend(images.iter().map(|png| json!({"inlineData":{"mimeType":"image/png","data":STANDARD.encode(png)}})));
                json!({"role":"user","parts":parts})
            }
            Message::Assistant(parts) => {
                let parts: Vec<_> = parts
                    .iter()
                    .map(|p| match p {
                        Part::Text(s) => json!({"text":s}),
                        Part::Reasoning(s) => json!({"text":s,"thought":true}),
                        Part::Call(c) => c.gemini_part.clone().unwrap_or_else(
                            || json!({"functionCall":{"name":c.name,"args":c.args,"id":c.id}}),
                        ),
                        Part::Signed(v) => v.clone(),
                    })
                    .collect();
                json!({"role":"model","parts":parts})
            }
            Message::Results(blocks) => {
                json!({"role":"user","parts":blocks.iter().map(result).collect::<Vec<_>>()})
            }
        })
        .collect();
    let mut body = json!({"contents":contents});
    if !chat.instructions.is_empty() {
        body["systemInstruction"] = json!({"parts":[{"text":chat.instructions}]})
    }
    if !chat.tools.is_empty() {
        // JSON Schema retains the registry's references and nested types.
        let tools: Vec<_> = chat
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name":t.name,"description":t.description,"parametersJsonSchema":t.schema
                })
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations":tools}]);
    }
    (format!("/v1beta/models/{model}:{method}"), body)
}
pub(super) fn read(v: &Value, r: &mut Reply, emit: &dyn Fn(Event)) -> Result<(), Problem> {
    let candidate = &v["candidates"][0];
    let usage = &v["usageMetadata"];
    r.usage.input = usage["promptTokenCount"].as_u64().or(r.usage.input);
    r.usage.cached = usage["cachedContentTokenCount"].as_u64().or(r.usage.cached);
    r.usage.output = usage["candidatesTokenCount"].as_u64().or(r.usage.output);
    for p in candidate["content"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(s) = p["text"].as_str().filter(|s| !s.is_empty()) {
            emit(if p["thought"] == true {
                Event::Reasoning(s.into())
            } else {
                Event::Text(s.into())
            });
        }
        // Signatures can accompany text, thought, or functionCall parts.
        // Even adjacent text parts must keep their original boundaries.
        if p["functionCall"].is_object() {
            r.parts.push(Part::Call(call(p)));
        } else {
            r.parts.push(Part::Signed(p.clone()));
        }
    }
    if v["promptFeedback"]["blockReason"].is_string() {
        return Err(Problem::Refused);
    }
    if let Some(reason) = candidate["finishReason"].as_str() {
        match reason {
            "SAFETY" | "PROHIBITED_CONTENT" | "RECITATION" | "BLOCKLIST" | "SPII"
                if r.text().is_empty() =>
            {
                return Err(Problem::Refused);
            }
            "MALFORMED_FUNCTION_CALL" | "UNEXPECTED_TOOL_CALL" => return Err(invalid()),
            _ => r.done = true,
        }
    }
    Ok(())
}
