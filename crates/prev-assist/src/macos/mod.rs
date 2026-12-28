//! Native networking and provider wire formats. A chat has one worker and
//! one ephemeral session. The panel never waits for a request to complete.
mod anthropic;
mod client;
mod gemini;
mod http;
mod local;
mod openai;
mod stream;
pub(crate) use client::{Client, listed_models};

use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use http::{Control, Turn};
use serde_json::json;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use stream::{Cut, Reply};

fn png_url(encoded: &str) -> String {
    format!("data:image/png;base64,{encoded}")
}

/// A conversation with a model on its own worker thread.
pub struct Chat {
    commands: mpsc::Sender<(u64, Command)>,
    control: Arc<Control>,
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.control.cancel();
    }
}

fn validate(choice: &ModelChoice, key: Option<&str>) -> Result<(), String> {
    if choice.provider.needs_key() && key.unwrap_or_default().trim().is_empty() {
        return Err("This model needs an API key.".into());
    }
    if choice.model.trim().is_empty() {
        return Err("Give the model's name.".into());
    }
    Ok(())
}

impl Chat {
    pub fn start(
        choice: ModelChoice,
        key: Option<String>,
        instructions: String,
        tools: Vec<ToolSpec>,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> Result<Chat, String> {
        validate(&choice, key.as_deref())?;
        let (commands, rx) = mpsc::channel();
        let control = Arc::new(Control::default());
        let worker = control.clone();
        std::thread::Builder::new()
            .name("prev-assist".into())
            .spawn(move || {
                let mut chat = Conversation::new(choice, key.as_deref(), instructions, tools);
                for (generation, command) in rx {
                    let turn = Turn {
                        control: &worker,
                        generation,
                    };
                    let emit = |event| {
                        if turn.current() {
                            on_event(event);
                        }
                    };
                    match command {
                        Command::Stop => {
                            chat.answer_waiting();
                            on_event(Event::Stopped);
                            continue;
                        }
                        Command::Model(choice, key) => {
                            if let Err(e) = validate(&choice, key.as_deref()) {
                                emit(Event::Failed(Problem::Other(e)));
                            } else {
                                chat.answer_waiting();
                                chat.client = Client::new(choice.provider, key.as_deref())
                                    .expect("validated key");
                                chat.choice = choice;
                                chat.forget_reasoning();
                            }
                            continue;
                        }
                        _ if !turn.current() => continue,
                        Command::Say(text, images) => {
                            chat.answer_waiting();
                            let question = chat.question(text, images);
                            let compact = chat
                                .choice
                                .context()
                                .is_some_and(|n| chat.last_input as f64 > n as f64 * COMPACT_AT);
                            // Keep the last full exchange when possible. If the first
                            // exchange alone filled the context, keep the new question.
                            let boundary = chat.boundary();
                            let keep = if boundary == 0 {
                                chat.history.len()
                            } else {
                                boundary
                            };
                            chat.history.push(question);
                            if compact && keep > 0 {
                                chat.compact(keep, &turn, &emit);
                            }
                        }
                        Command::Results(results) => {
                            if !chat.accept(results) {
                                continue;
                            }
                        }
                    }
                    if turn.current() {
                        chat.turn(&turn, &emit);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { commands, control })
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send((self.control.generation(), command));
    }

    pub fn set_model(&self, choice: ModelChoice, key: Option<String>) {
        self.send(Command::Model(choice, key));
    }

    pub fn stop(&self) {
        self.control.cancel();
        self.send(Command::Stop);
    }

    pub fn say(&self, text: impl Into<String>) {
        self.say_with_images(text.into(), Vec::new());
    }

    pub fn say_with_images(&self, text: String, images: Vec<std::sync::Arc<[u8]>>) {
        self.send(Command::Say(text, images));
    }

    pub fn results(&self, results: Vec<ToolResult>) {
        self.send(Command::Results(results));
    }
}

pub fn test(choice: &ModelChoice, key: Option<&str>) -> Result<(), Problem> {
    trial(choice, key, RATE_WAIT)
}

fn trial(choice: &ModelChoice, key: Option<&str>, wait: Duration) -> Result<(), Problem> {
    validate(choice, key).map_err(Problem::Other)?;
    let chat = Conversation::new(choice.clone(), key, String::new(), vec![]);
    let control = Control::default();
    let turn = Turn {
        control: &control,
        generation: 0,
    };
    let msg = [Message::User("Reply with OK.".into(), vec![])];
    let run = || chat.request(&msg, false, &turn, &|_| {}).map(|_| ());
    let result = match run() {
        Err(Problem::RateLimited(_)) => {
            std::thread::sleep(wait);
            run()
        }
        result => result,
    };
    match result {
        // A model that thinks for as long as it may has answered too.
        Err(problem) if problem == Cut::Length.problem() => Ok(()),
        result => result,
    }
}

#[derive(Clone, Default)]
struct Call {
    id: String,
    name: String,
    args: Value,
    gemini_part: Option<Value>,
}

impl ToolSpec {
    fn function(&self) -> Value {
        json!({"name": self.name, "description": self.description, "parameters": self.schema})
    }
}

#[derive(Clone)]
enum Part {
    Text(String),
    Reasoning(String),
    Call(Call),
    Signed(Value),
}

impl Part {
    fn call(&self) -> Option<&Call> {
        match self {
            Self::Call(call) => Some(call),
            _ => None,
        }
    }
}

const NO_VISION: &str = "(A picture, left out: this model cannot see pictures. Read the text with \
                         page_text or search instead.)";

struct ResultBlock {
    call: Call,
    content: Vec<Content<String>>,
    failed: bool,
}

impl ResultBlock {
    fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|p| match p {
                Content::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

enum Message {
    User(String, Vec<String>),
    Assistant(Vec<Part>),
    Results(Vec<ResultBlock>),
}

impl Message {
    fn user(text: String, images: Vec<Arc<[u8]>>) -> Self {
        Self::User(
            text,
            images.into_iter().map(|png| STANDARD.encode(png)).collect(),
        )
    }

    /// What a model that cannot see pictures gets. The chat keeps them for
    /// one that can.
    fn without_pictures(&self) -> Self {
        match self {
            Self::User(text, images) if images.is_empty() => Self::User(text.clone(), vec![]),
            Self::User(text, _) => Self::User(format!("{text}\n\n{NO_VISION}"), vec![]),
            Self::Assistant(parts) => Self::Assistant(parts.clone()),
            Self::Results(blocks) => Self::Results(
                blocks
                    .iter()
                    .map(|block| ResultBlock {
                        call: block.call.clone(),
                        content: block
                            .content
                            .iter()
                            .map(|part| match part {
                                Content::Text(text) => Content::Text(text.clone()),
                                Content::Png(_) => Content::Text(NO_VISION.into()),
                            })
                            .collect(),
                        failed: block.failed,
                    })
                    .collect(),
            ),
        }
    }
}

struct Conversation {
    choice: ModelChoice,
    client: Client,
    instructions: String,
    tools: Vec<ToolSpec>,
    history: Vec<Message>,
    waiting: Vec<(String, Call, Option<ToolResult>)>,
    next_id: u64,
    last_input: u64,
}

impl Conversation {
    fn new(
        choice: ModelChoice,
        key: Option<&str>,
        instructions: String,
        tools: Vec<ToolSpec>,
    ) -> Self {
        Self {
            client: Client::new(choice.provider, key).expect("validated key"),
            choice,
            instructions,
            tools,
            history: vec![],
            waiting: vec![],
            next_id: 0,
            last_input: 0,
        }
    }

    /// The next question, together with one still unanswered after a stop or
    /// a failure: providers expect questions and answers to take turns.
    /// The same question asked again goes once.
    fn question(&mut self, text: String, images: Vec<Arc<[u8]>>) -> Message {
        let mut next = Message::user(text, images);
        if let Some(Message::User(earlier, pictures)) =
            self.history.pop_if(|m| matches!(m, Message::User(..)))
            && let Message::User(text, images) = &mut next
            && earlier != *text
        {
            *text = format!("{earlier}\n\n{text}");
            images.splice(0..0, pictures);
        }
        next
    }

    fn answer_waiting(&mut self) {
        let stopped = self
            .waiting
            .iter()
            .filter(|(_, _, r)| r.is_none())
            .map(|(id, _, _)| ToolResult {
                id: id.clone(),
                content: vec![Content::Text("The user stopped this.".into())],
                failed: true,
            })
            .collect();
        self.accept(stopped);
    }

    fn accept(&mut self, results: Vec<ToolResult>) -> bool {
        for result in results {
            if let Some((_, _, slot)) = self.waiting.iter_mut().find(|(id, _, _)| *id == result.id)
            {
                slot.get_or_insert(result);
            }
        }
        if self.waiting.is_empty() || self.waiting.iter().any(|(_, _, r)| r.is_none()) {
            return false;
        }
        let blocks = self
            .waiting
            .drain(..)
            .map(|(_, call, result)| {
                let ToolResult {
                    mut content,
                    failed,
                    ..
                } = result.expect("all calls answered");
                if content.is_empty() {
                    content.push(Content::Text(
                        if failed { "The tool failed." } else { "Done." }.into(),
                    ));
                }
                // Store just the wire representation. Every later request
                // repeats this history, including pictures from tools.
                let content = content
                    .into_iter()
                    .map(|part| match part {
                        Content::Text(text) => Content::Text(text),
                        Content::Png(png) => Content::Png(STANDARD.encode(png)),
                    })
                    .collect();

                ResultBlock {
                    call,
                    content,
                    failed,
                }
            })
            .collect();
        self.history.push(Message::Results(blocks));
        true
    }

    fn forget_reasoning(&mut self) {
        for (_, call, _) in &mut self.waiting {
            call.gemini_part = None;
        }
        self.history.retain_mut(|m| {
            if let Message::Results(blocks) = m {
                blocks.iter_mut().for_each(|b| b.call.gemini_part = None);
            }
            let Message::Assistant(parts) = m else {
                return true;
            };
            parts.retain_mut(|p| match p {
                Part::Reasoning(_) => false,
                Part::Call(c) => {
                    c.gemini_part = None;
                    true
                }
                Part::Signed(v) if v["thought"] != true => {
                    if let Some(text) = v["text"].as_str().filter(|s| !s.is_empty()) {
                        *p = Part::Text(text.into());
                        true
                    } else {
                        false
                    }
                }
                Part::Signed(_) => false,
                Part::Text(_) => true,
            });
            !parts.is_empty()
        });
    }

    fn request(
        &self,
        history: &[Message],
        stream: bool,
        turn: &Turn<'_>,
        emit: &dyn Fn(Event),
    ) -> Result<Reply, Problem> {
        let without_pictures: Vec<Message>;
        let history = if self.choice.vision == Some(false) {
            without_pictures = history.iter().map(Message::without_pictures).collect();
            &without_pictures
        } else {
            history
        };
        let (path, mut body) = match self.choice.provider {
            Provider::Anthropic => anthropic::request(self, history),
            Provider::OpenAi => openai::request(self, history),
            Provider::Gemini => gemini::request(self, history, stream),
            Provider::Ollama | Provider::OpenAiCompatible => local::request(self, history, stream),
        };
        if self.choice.provider != Provider::Gemini {
            body["model"] = json!(self.choice.model.trim());
            body["stream"] = json!(stream);
        }
        let started = Instant::now();
        let reply = self
            .client
            .complete(&self.choice, path, body, stream, turn, emit)?;
        if stream || !self.history.is_empty() {
            log_request(|| {
                json!({
                    "instructions": self.instructions.len(),
                    "tools": self.tools.iter().map(ToolSpec::function).collect::<Value>().to_string().len(),
                    "messages": self.history.len(),
                    "input_tokens": reply.usage.input,
                    "cached_tokens": reply.usage.cached,
                    "cache_written_tokens": reply.usage.written,
                    "output_tokens": reply.usage.output,
                    "seconds": (started.elapsed().as_secs_f64() * 10.).round() / 10.,
                    "calls": reply.parts.iter().filter_map(Part::call).map(|c| &c.name).collect::<Vec<_>>(),
                    "summary": !stream,
                })
            });
        }
        Ok(reply)
    }

    fn turn(&mut self, turn: &Turn<'_>, emit: &dyn Fn(Event)) {
        let mut result = self.request(&self.history, true, turn, emit);
        if matches!(result, Err(Problem::ContextTooSmall))
            && turn.current()
            && self.shorten_old_results()
        {
            emit(Event::Shortened);
            result = self.request(&self.history, true, turn, emit);
        }
        if !turn.current() {
            return;
        }
        let mut reply = match result {
            Ok(r) => r,
            Err(e) => {
                // What the model would not take must not go with every later
                // question.
                if matches!(
                    e,
                    Problem::ContextTooSmall | Problem::Refused | Problem::Other(_)
                ) {
                    self.history.pop_if(|m| matches!(m, Message::User(..)));
                }
                return emit(Event::Failed(e));
            }
        };
        if let Some(input) = reply.usage.input {
            self.last_input = input;
        }
        if let Some(cut) = reply.cut {
            emit(Event::Text(cut.note().into()));
        }
        let mut calls = vec![];
        for part in &mut reply.parts {
            let Part::Call(call) = part else { continue };
            self.next_id += 1;
            let id = format!("call-{}", self.next_id);
            if call.id.is_empty() {
                call.id = id.clone();
            }
            calls.push(ToolCall {
                id: id.clone(),
                name: call.name.clone(),
                arguments: call.args.clone(),
            });
            self.waiting.push((id, call.clone(), None));
        }
        self.history.push(Message::Assistant(reply.parts));
        emit(if calls.is_empty() {
            Event::Done
        } else {
            Event::ToolCalls(calls)
        });
    }

    fn boundary(&self) -> usize {
        self.history
            .iter()
            .rposition(|m| matches!(m, Message::User(..)))
            .unwrap_or(0)
    }

    fn shorten_old_results(&mut self) -> bool {
        let boundary = self.boundary();
        let mut changed = false;
        for msg in &mut self.history[..boundary] {
            if let Message::Results(results) = msg {
                for r in results {
                    if r.content.iter().any(|p| matches!(p, Content::Png(_)))
                        || r.text().len() > OLD_RESULT_LIMIT
                    {
                        r.content = vec![Content::Text(format!(
                            "(This {} result was left out to make room; call the tool again if it is needed.)",
                            r.call.name
                        ))];
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.forget_outdated_thinking();
        }
        changed
    }

    /// Claude signs its thinking together with everything before it, and
    /// refuses the whole conversation once any of that has changed.
    fn forget_outdated_thinking(&mut self) {
        if self.choice.provider == Provider::Anthropic {
            self.forget_reasoning();
        }
    }

    fn compact(&mut self, boundary: usize, turn: &Turn<'_>, emit: &dyn Fn(Event)) {
        emit(Event::Compacting);
        let mut kept = self.history.split_off(boundary);
        self.history
            .push(Message::User(COMPACT_PROMPT.into(), vec![]));
        let result = self.request(&self.history, false, turn, &|_| {});
        self.history.pop();
        // Half a summary would lose the rest of the chat without a word.
        let summary = result
            .ok()
            .filter(|r| r.cut.is_none())
            .map(|r| r.text())
            .unwrap_or_default();
        if !turn.current() || summary.trim().is_empty() {
            self.history.append(&mut kept);
            if turn.current() && self.shorten_old_results() {
                emit(Event::Shortened);
            }
            return;
        }
        if let Message::User(text, _) = &mut kept[0] {
            *text = format!(
                "(Our conversation before this was too long to keep, so here is your summary of it.)\n\n{}\n\n{text}",
                summary.trim()
            );
        }
        self.history = kept;
        self.forget_outdated_thinking();
        self.last_input = 0;
        emit(Event::Compacted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[test]
    fn captured_page_is_one_user_image_on_each_backend() {
        let bytes = b"one page only";
        let encoded = STANDARD.encode(bytes);
        for provider in Provider::ALL {
            let choice = ModelChoice {
                provider,
                model: "test".into(),
                address: Some("http://127.0.0.1:9999".into()),
                context: None,
                vision: Some(true),
            };
            let chat = Conversation::new(choice, Some("test"), String::new(), vec![]);
            let history = [Message::user(
                "Selected page".into(),
                vec![bytes.as_slice().into()],
            )];
            let (_, request) = match provider {
                Provider::OpenAi => openai::request(&chat, &history),
                Provider::Gemini => gemini::request(&chat, &history, false),
                Provider::Anthropic => anthropic::request(&chat, &history),
                _ => local::request(&chat, &history, false),
            };
            let body = request.to_string();
            assert_eq!(body.matches(&encoded).count(), 1);
            assert!(body.contains("Selected page"));
        }
    }

    #[test]
    fn trials_retry_rate_limits_exactly_once() {
        assert_eq!(RATE_WAIT, Duration::from_secs(10));
        for status in [200, 429] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let choice = ModelChoice {
                provider: Provider::Ollama,
                model: "trial".into(),
                address: Some(format!("http://{}", listener.local_addr().unwrap())),
                context: Some(65536),
                vision: None,
            };
            let server = std::thread::spawn(move || {
                for code in [429, status] {
                    let (mut socket, _) = listener.accept().unwrap();
                    socket
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut reader = BufReader::new(&mut socket);
                    let mut len = 0;
                    loop {
                        let mut line = String::new();
                        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                        if line.trim().is_empty() {
                            break;
                        }
                        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                            len = n.trim().parse().unwrap();
                        }
                    }
                    let mut bytes = vec![0; len];
                    reader.read_exact(&mut bytes).unwrap();
                    let req: Value = serde_json::from_slice(&bytes).unwrap();
                    assert_eq!(req["stream"], false);
                    assert_eq!(req["options"]["num_ctx"], 65536);
                    let reply = if code == 429 {
                        json!({"error":"wait"})
                    } else {
                        json!({"message":{"content":"OK"},"done":true})
                    };
                    write!(socket, "HTTP/1.1 {code} Reply\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{reply}").unwrap();
                }
            });
            let actual = trial(&choice, None, Duration::ZERO);
            server.join().unwrap();
            assert_eq!(
                actual,
                if status == 200 {
                    Ok(())
                } else {
                    Err(Problem::RateLimited("wait".into()))
                }
            );
        }
    }
}
