//! Frame bytes before decoding UTF-8. A network callback can split anywhere,
//! including between CR and LF or inside a four-byte character.
use super::*;
use std::collections::BTreeMap;

pub(super) fn invalid() -> Problem {
    Problem::Other("The model sent an invalid or incomplete reply.".into())
}

#[derive(Default)]
pub(super) struct Usage {
    pub input: Option<u64>,
    pub cached: Option<u64>,
    pub written: Option<u64>,
    pub output: Option<u64>,
}

impl Usage {
    pub fn merge(
        &mut self,
        input: Option<u64>,
        cached: Option<u64>,
        written: Option<u64>,
        output: Option<u64>,
    ) {
        self.input = input.or(self.input);
        self.cached = cached.or(self.cached);
        self.written = written.or(self.written);
        self.output = output.or(self.output);
    }
}

#[derive(Default)]
pub(super) struct Pending {
    pub id: String,
    pub name: String,
    pub args: String,
}

pub(super) fn finish_pending(calls: BTreeMap<u64, Pending>, r: &mut Reply) -> Result<(), Problem> {
    for c in calls.into_values() {
        let args = if c.args.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&c.args).map_err(|_| invalid())?
        };
        r.parts.push(Part::Call(Call {
            gemini_part: None,
            id: c.id,
            name: c.name,
            args,
        }));
    }
    Ok(())
}

/// Why a reply stopped before its end.
#[derive(Clone, Copy)]
pub(super) enum Cut {
    /// It reached the longest reply asked for, thinking included.
    Length,
    /// The conversation filled everything the model can read at once.
    Context,
    /// The provider's own filter stopped it.
    Filter,
}

impl Cut {
    /// What the panel adds under an answer that stops short.
    pub fn note(self) -> &'static str {
        match self {
            Self::Length => {
                "\n\n*This answer was cut off at the model’s length limit. Ask it to go on for the rest.*"
            }
            Self::Context => {
                "\n\n*This answer was cut off because the conversation is as long as the model can read. Start a new chat to go on.*"
            }
            Self::Filter => {
                "\n\n*The provider’s filter stopped this answer before it was finished.*"
            }
        }
    }

    /// What to say when nothing of the reply can be used.
    pub fn problem(self) -> Problem {
        match self {
            Self::Length => Problem::Other(
                "The reply reached its length limit before it was finished. Try again, or ask for less at once."
                    .into(),
            ),
            Self::Context => Problem::ContextTooSmall,
            Self::Filter => Problem::Refused,
        }
    }
}

#[derive(Default)]
pub(super) struct Reply {
    pub usage: Usage,
    pub parts: Vec<Part>,
    pub done: bool,
    pub cut: Option<Cut>,
}

impl Reply {
    pub fn text(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Text(t) => Some(t.as_str()),
                Part::Signed(v) if v["thought"] != true => v["text"].as_str(),
                _ => None,
            })
            .collect()
    }

    pub fn push(&mut self, text: &Value, reasoning: bool, emit: &dyn Fn(Event)) {
        let Some(s) = text.as_str().filter(|s| !s.is_empty()) else {
            return;
        };
        emit(if reasoning {
            Event::Reasoning(s.into())
        } else {
            Event::Text(s.into())
        });
        match (self.parts.last_mut(), reasoning) {
            (Some(Part::Text(t)), false) | (Some(Part::Reasoning(t)), true) => t.push_str(s),
            (_, true) => self.parts.push(Part::Reasoning(s.into())),
            (_, false) => self.parts.push(Part::Text(s.into())),
        }
    }
}

pub(super) struct Decoder<'a> {
    provider: Provider,
    streaming: bool,
    emit: &'a dyn Fn(Event),
    line: Vec<u8>,
    data: Vec<u8>,
    event: String,
    reply: Reply,
    anthropic: anthropic::Blocks,
    responses: openai::Items,
    local: local::Calls,
}

impl<'a> Decoder<'a> {
    pub fn new(provider: Provider, streaming: bool, emit: &'a dyn Fn(Event)) -> Self {
        Self {
            provider,
            streaming,
            emit,
            line: vec![],
            data: vec![],
            event: String::new(),
            reply: Reply::default(),
            anthropic: Default::default(),
            responses: Default::default(),
            local: Default::default(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), Problem> {
        if !self.streaming {
            self.data.extend_from_slice(bytes);
            return Ok(());
        }
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if let Some(rest) = part.strip_suffix(b"\n") {
                self.line.extend_from_slice(rest);
                self.line_end()?;
            } else {
                self.line.extend_from_slice(part);
            }
        }
        Ok(())
    }

    fn line_end(&mut self) -> Result<(), Problem> {
        if self.line.last() == Some(&b'\r') {
            self.line.pop();
        }
        if self.provider == Provider::Ollama {
            std::mem::swap(&mut self.line, &mut self.data);
            self.dispatch()?;
        } else if self.line.is_empty() {
            self.dispatch()?;
        } else if let Some(value) = self.line.strip_prefix(b"data:") {
            if !self.data.is_empty() {
                self.data.push(b'\n');
            }
            self.data
                .extend_from_slice(value.strip_prefix(b" ").unwrap_or(value));
        } else if let Some(value) = self.line.strip_prefix(b"event:") {
            self.event = std::str::from_utf8(value)
                .map_err(|_| invalid())?
                .trim()
                .into();
        }
        self.line.clear();
        Ok(())
    }

    fn dispatch(&mut self) -> Result<(), Problem> {
        let event = std::mem::take(&mut self.event);
        if self.data.is_empty() {
            return Ok(());
        }
        if self.data.trim_ascii() == b"[DONE]"
            && matches!(self.provider, Provider::OpenAiCompatible | Provider::OpenAi)
        {
            if self.provider == Provider::OpenAiCompatible {
                self.reply.done = true;
            }
            self.data.clear();
            return Ok(());
        }
        let mut v: Value = serde_json::from_slice(&self.data).map_err(|_| invalid())?;
        self.data.clear();
        if !v.is_object() {
            return Err(invalid());
        }
        if !event.is_empty() && v["type"].is_null() {
            v["type"] = Value::String(event);
        }
        if !v["error"].is_null() || v["type"] == "error" || v["type"] == "response.failed" {
            let error = if v["response"]["error"].is_null() {
                &v
            } else {
                &v["response"]
            };
            let status = match error["error"]["type"]
                .as_str()
                .or(error["error"]["code"].as_str())
            {
                Some("rate_limit_error" | "rate_limit_exceeded") => Some(429),
                Some("overloaded_error" | "api_error") => Some(529),
                Some("authentication_error" | "invalid_api_key") => Some(401),
                Some("not_found_error" | "model_not_found") => Some(404),
                _ => error["error"]["code"]
                    .as_u64()
                    .and_then(|n| n.try_into().ok()),
            };
            return Err(Problem::response(status, &error.to_string(), false));
        }
        let r = &mut self.reply;
        match self.provider {
            Provider::Anthropic => self.anthropic.read(&v, self.streaming, r, self.emit),
            Provider::OpenAi => self.responses.read(&v, self.streaming, r, self.emit),
            Provider::Gemini => gemini::read(&v, r, self.emit),
            Provider::OpenAiCompatible => self.local.read(&v, self.streaming, r, self.emit),
            Provider::Ollama => local::ollama(&v, r, self.emit),
        }
    }

    pub fn finish(mut self) -> Result<Reply, Problem> {
        if !self.line.is_empty() {
            self.line_end()?;
        }
        self.dispatch()?;
        if !self.reply.done {
            return Err(invalid());
        }
        if let Some(cut) = self.reply.cut {
            let parts = &mut self.reply.parts;
            // Thinking that was cut off has no signature to send back.
            while matches!(parts.last(), Some(Part::Signed(v)) if v["thought"] == true || !v["text"].is_string())
            {
                parts.pop();
            }
            // A step the model had not finished asking for must not run.
            if parts.iter().any(|p| p.call().is_some()) || self.reply.text().trim().is_empty() {
                return Err(cut.problem());
            }
            return Ok(self.reply);
        }
        match self.provider {
            Provider::OpenAi => self.responses.finish(&mut self.reply)?,
            Provider::OpenAiCompatible => self.local.finish(&mut self.reply)?,
            Provider::Anthropic if !self.anthropic.is_empty() => return Err(invalid()),
            _ => {}
        }
        if self.reply.parts.is_empty() {
            return Err(invalid());
        }
        let mut ids = std::collections::HashSet::new();
        for call in self.reply.parts.iter().filter_map(Part::call) {
            if (!call.id.is_empty() && !ids.insert(&call.id))
                || call.name.is_empty()
                || !call.args.is_object()
                || (matches!(self.provider, Provider::Anthropic | Provider::OpenAi)
                    && call.id.is_empty())
            {
                return Err(invalid());
            }
        }
        Ok(self.reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_byte_boundary() {
        let s = ": ping\r\ndata: {\"choices\":\r\ndata: [{\"delta\":{\"content\":\"é—🎉\"}}]}\r\n\r\ndata: [DONE]\n\n";
        for width in 1..=s.len() {
            let mut d = Decoder::new(Provider::OpenAiCompatible, true, &|_| {});
            for bytes in s.as_bytes().chunks(width) {
                d.feed(bytes).unwrap();
            }
            assert_eq!(d.finish().unwrap().text(), "é—🎉");
        }
    }
}
